//! macOS `AppKit` bridge (`NSApp.mainMenu` + safe `Weak<NSWindow>` chrome sync).

use super::model::{
    decode_menu_tag, encode_menu_tag, matches_macos_key_equivalent,
    parse_macos_double_click_action, resolve_macos_menu_event_key, MacKeyEquivalent,
    MacMenuCommand, MacMenuItemSpec, MacMenuRole, MacMenuSpec, MacTitlebarDoubleClickAction,
    NativeSystemSelector,
};
use crossbeam_channel::{Receiver, Sender};
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSEventModifierFlags, NSEventType, NSMenu, NSMenuDelegate, NSMenuItem,
    NSTitlebarSeparatorStyle, NSView, NSWindow, NSWindowTitleVisibility,
};
use objc2_foundation::{MainThreadMarker, NSObject, NSObjectProtocol, NSString, NSUserDefaults};
use parking_lot::Mutex;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Transparent `Option<Sel>` slot implementing [`objc2::RefEncode`] so `*mut SelSlot`
/// registers with the exact Objective-C `^:` (`SEL *`) encoding.
#[repr(transparent)]
struct SelSlot(Option<Sel>);

// SAFETY: `Option<Sel>` has the exact ABI and nullability of Objective-C `SEL` (`:`), so a
// pointer `*mut SelSlot` matches Objective-C `SEL *` (`^:`).
unsafe impl objc2::RefEncode for SelSlot {
    const ENCODING_REF: objc2::Encoding = objc2::Encoding::Pointer(&objc2::Encoding::Sel);
}

fn extract_quit_key_equivalent(spec: &MacMenuSpec) -> Option<MacKeyEquivalent> {
    spec.items.iter().find_map(|item| match item {
        MacMenuItemSpec::Command {
            command: MacMenuCommand::Action(crag_core::ActionId::ExitApp),
            key_equivalent,
            ..
        } => key_equivalent.clone(),
        _ => None,
    })
}

struct DispatchTable {
    /// Partitioned command slots indexed by `[top_menu_idx][cmd_idx]` so individual top-level
    /// menus can be updated in place without invalidating tags in untouched menus.
    menu_commands: Vec<Vec<MacMenuCommand>>,
    tx: Sender<MacMenuCommand>,
    egui_ctx: egui::Context,
    /// Pointer identities of the top-level App / View / Window menus for zero-alloc chord matching.
    /// Never dereferenced — compared solely against the live `&NSMenu` passed by `AppKit`.
    app_menu_ptr: usize,
    view_menu_ptr: usize,
    window_menu_ptr: usize,
    /// Active key equivalent for `ActionId::ExitApp` from the `AppMenu` spec (or `None` if unbound).
    quit_key_equivalent: Option<MacKeyEquivalent>,
}

struct TargetIvars {
    dispatch: Arc<Mutex<DispatchTable>>,
    recording_shortcut: Arc<AtomicBool>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no subclassing restrictions.
    // - `TextCragMenuTarget` is `MainThreadOnly` and does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = TargetIvars]
    struct TextCragMenuTarget;

    unsafe impl NSObjectProtocol for TextCragMenuTarget {}

    unsafe impl NSMenuDelegate for TextCragMenuTarget {}

    impl TextCragMenuTarget {
        #[unsafe(method(onTextCragMenuAction:))]
        fn on_textcrag_menu_action(&self, sender: Option<&NSMenuItem>) {
            let Some(sender) = sender else {
                return;
            };
            let Some((menu_idx, cmd_idx)) = decode_menu_tag(sender.tag()) else {
                return;
            };
            let guard = self.ivars().dispatch.lock();
            if let Some(cmd) = guard
                .menu_commands
                .get(menu_idx)
                .and_then(|cmds| cmds.get(cmd_idx))
                .cloned()
            {
                let _ = guard.tx.send(cmd);
                guard.egui_ctx.request_repaint();
            }
        }

        #[unsafe(method(onTextCragQuitAction:))]
        fn on_textcrag_quit_action(&self, _sender: Option<&AnyObject>) {
            let guard = self.ivars().dispatch.lock();
            let _ = guard
                .tx
                .send(MacMenuCommand::Action(crag_core::ActionId::ExitApp));
            guard.egui_ctx.request_repaint();
        }

        /// Intercepts only reserved macOS OS-level menu chords (`Cmd+H`, `Opt+Cmd+H`,
        /// `Cmd+M`, `Ctrl+Cmd+F`, plus the live `ExitApp` key equivalent) and passes all other
        /// key equivalents straight through to `winit` -> `egui` so `TextEdit` editing chords,
        /// context-scoped keymaps, and Settings shortcut recording never collide with `NSMenu`.
        #[unsafe(method(menuHasKeyEquivalent:forEvent:target:action:))]
        unsafe fn menu_has_key_equivalent(
            &self,
            menu: &NSMenu,
            event: &NSEvent,
            target: *mut *mut AnyObject,
            action: *mut SelSlot,
        ) -> Bool {
            // SAFETY: AppKit passes valid out-pointers for `target` (`id*`) and `action` (`SEL*`,
            // ABI-identical to `*mut SelSlot`).
            unsafe {
                if !target.is_null() {
                    *target = std::ptr::null_mut();
                }
                if !action.is_null() {
                    (*action).0 = None;
                }
            }

            if event.isARepeat() || self.ivars().recording_shortcut.load(Ordering::Relaxed) {
                return Bool::NO;
            }

            let mods = event.modifierFlags()
                & (NSEventModifierFlags::Command
                    | NSEventModifierFlags::Shift
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Control);
            let cmd = mods.contains(NSEventModifierFlags::Command);
            let shift = mods.contains(NSEventModifierFlags::Shift);
            let option = mods.contains(NSEventModifierFlags::Option);
            let control = mods.contains(NSEventModifierFlags::Control);

            let cmd_only = cmd && !shift && !option && !control;
            let opt_cmd = cmd && option && !shift && !control;
            let ctrl_cmd = cmd && control && !shift && !option;

            let menu_ptr = std::ptr::from_ref(menu) as usize;
            let (is_app_menu, is_view_menu, is_window_menu, matching_quit_ke) = {
                let guard = self.ivars().dispatch.lock();
                let is_app = guard.app_menu_ptr != 0 && menu_ptr == guard.app_menu_ptr;
                let is_view = guard.view_menu_ptr != 0 && menu_ptr == guard.view_menu_ptr;
                let is_win = guard.window_menu_ptr != 0 && menu_ptr == guard.window_menu_ptr;
                let quit_ke = if is_app {
                    guard
                        .quit_key_equivalent
                        .as_ref()
                        .filter(|ke| {
                            ke.cmd == cmd
                                && ke.shift == shift
                                && ke.option == option
                                && ke.control == control
                        })
                        .cloned()
                } else {
                    None
                };
                (is_app, is_view, is_win, quit_ke)
            };

            let can_match_app_system = is_app_menu && (cmd_only || opt_cmd);
            let can_match_window_system = is_window_menu && cmd_only;
            let can_match_view_system = is_view_menu && ctrl_cmd;
            if !can_match_app_system
                && !can_match_window_system
                && !can_match_view_system
                && matching_quit_ke.is_none()
            {
                return Bool::NO;
            }

            let chars_owned = event
                .charactersIgnoringModifiers()
                .map(|ns| ns.to_string());
            let Some(key) =
                resolve_macos_menu_event_key(chars_owned.as_deref(), event.keyCode())
            else {
                return Bool::NO;
            };

            if is_app_menu {
                if let Some(ref quit_ke) = matching_quit_ke {
                    if matches_macos_key_equivalent(quit_ke, key, cmd, shift, option, control) {
                        // SAFETY: `self` outlives the menu bar and implements `onTextCragQuitAction:`.
                        unsafe {
                            if !target.is_null() {
                                *target = std::ptr::from_ref(self).cast_mut().cast();
                            }
                            if !action.is_null() {
                                (*action).0 = Some(sel!(onTextCragQuitAction:));
                            }
                        }
                        return Bool::YES;
                    }
                }
                if cmd_only && key == 'h' {
                    // SAFETY: Out-pointer checked non-null.
                    unsafe {
                        if !action.is_null() {
                            (*action).0 = Some(sel!(hide:));
                        }
                    }
                    return Bool::YES;
                }
                if opt_cmd && key == 'h' {
                    // SAFETY: Out-pointer checked non-null.
                    unsafe {
                        if !action.is_null() {
                            (*action).0 = Some(sel!(hideOtherApplications:));
                        }
                    }
                    return Bool::YES;
                }
            } else if is_window_menu && cmd_only && key == 'm' {
                // SAFETY: Out-pointer checked non-null.
                unsafe {
                    if !action.is_null() {
                        (*action).0 = Some(sel!(performMiniaturize:));
                    }
                }
                return Bool::YES;
            } else if is_view_menu && ctrl_cmd && key == 'f' {
                // SAFETY: Out-pointer checked non-null.
                unsafe {
                    if !action.is_null() {
                        (*action).0 = Some(sel!(toggleFullScreen:));
                    }
                }
                return Bool::YES;
            }

            Bool::NO
        }
    }
);

impl TextCragMenuTarget {
    fn new(
        mtm: MainThreadMarker,
        dispatch: Arc<Mutex<DispatchTable>>,
        recording_shortcut: Arc<AtomicBool>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars {
            dispatch,
            recording_shortcut,
        });
        // SAFETY: `NSObject`'s designated initializer `init` is always valid on an allocated subclass.
        unsafe { msg_send![super(this), init] }
    }
}

struct InstalledMenuBar {
    main_menu: Retained<NSMenu>,
    top_menus: Vec<(MacMenuRole, String, Retained<NSMenu>)>,
    last_specs: Vec<MacMenuSpec>,
    services_menu: Option<Retained<NSMenu>>,
    editor_tabs_menu: Option<Retained<NSMenu>>,
}

pub(super) struct MacMenuBridge {
    target: Retained<TextCragMenuTarget>,
    dispatch: Arc<Mutex<DispatchTable>>,
    recording_shortcut: Arc<AtomicBool>,
    installed: RefCell<Option<InstalledMenuBar>>,
    rx: Receiver<MacMenuCommand>,
}

fn menu_uses_appkit_autoenable(spec: &MacMenuSpec) -> bool {
    matches!(
        spec.role,
        MacMenuRole::AppMenu | MacMenuRole::ServicesMenu | MacMenuRole::WindowsMenu
    ) || spec
        .items
        .iter()
        .any(|i| matches!(i, MacMenuItemSpec::SystemAction { .. }))
}

fn clear_owned_menu_children(
    menu: &NSMenu,
    our_target_ptr: *const AnyObject,
    services_menu_ptr: Option<*const NSMenu>,
) {
    let count = menu.numberOfItems();
    for idx in 0..count {
        let Some(item) = menu.itemAtIndex(idx) else {
            continue;
        };
        if let Some(target) = item.target() {
            if std::ptr::eq(Retained::as_ptr(&target), our_target_ptr) {
                // SAFETY: Clearing target & action on an item owned by our menu bar.
                unsafe {
                    item.setTarget(None);
                    item.setAction(None);
                }
            }
        }
        if let Some(sub) = item.submenu() {
            if services_menu_ptr.is_some_and(|svc| std::ptr::eq(Retained::as_ptr(&sub), svc)) {
                item.setSubmenu(None);
            } else {
                clear_owned_menu_tree(&sub, our_target_ptr, services_menu_ptr);
            }
        }
    }
}

fn clear_owned_menu_tree(
    menu: &NSMenu,
    our_target_ptr: *const AnyObject,
    services_menu_ptr: Option<*const NSMenu>,
) {
    if services_menu_ptr.is_some_and(|svc| std::ptr::eq(menu, svc)) {
        return;
    }
    if let Some(del) = menu.delegate() {
        if std::ptr::eq(Retained::as_ptr(&del).cast::<AnyObject>(), our_target_ptr) {
            menu.setDelegate(None);
        }
    }
    clear_owned_menu_children(menu, our_target_ptr, services_menu_ptr);
}

impl Drop for MacMenuBridge {
    fn drop(&mut self) {
        {
            let mut guard = self.dispatch.lock();
            guard.menu_commands.clear();
            guard.app_menu_ptr = 0;
            guard.view_menu_ptr = 0;
            guard.window_menu_ptr = 0;
            guard.quit_key_equivalent = None;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let our_target_ptr: *const AnyObject = Retained::as_ptr(&self.target).cast();
        let services_ptr = self
            .installed
            .borrow()
            .as_ref()
            .and_then(|inst| inst.services_menu.as_deref().map(std::ptr::from_ref));
        if let Some(installed) = self.installed.borrow_mut().take() {
            clear_owned_menu_tree(&installed.main_menu, our_target_ptr, services_ptr);
        }
        let app = NSApplication::sharedApplication(mtm);
        if let Some(current_main) = app.mainMenu() {
            clear_owned_menu_tree(&current_main, our_target_ptr, services_ptr);
        }
    }
}

struct MenuBuildCtx<'a> {
    mtm: MainThreadMarker,
    menu_idx: usize,
    delegate: &'a ProtocolObject<dyn NSMenuDelegate>,
    commands: &'a mut Vec<MacMenuCommand>,
    services_menu: &'a mut Option<Retained<NSMenu>>,
    editor_tabs_menu: &'a mut Option<Retained<NSMenu>>,
}

impl MacMenuBridge {
    pub(super) fn new(egui_ctx: egui::Context) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let dispatch = Arc::new(Mutex::new(DispatchTable {
            menu_commands: Vec::new(),
            tx,
            egui_ctx,
            app_menu_ptr: 0,
            view_menu_ptr: 0,
            window_menu_ptr: 0,
            quit_key_equivalent: None,
        }));
        let recording_shortcut = Arc::new(AtomicBool::new(false));
        let target =
            TextCragMenuTarget::new(mtm, Arc::clone(&dispatch), Arc::clone(&recording_shortcut));
        Some(Self {
            target,
            dispatch,
            recording_shortcut,
            installed: RefCell::new(None),
            rx,
        })
    }

    pub(super) fn set_shortcut_recording(&self, recording: bool) {
        self.recording_shortcut.store(recording, Ordering::Relaxed);
    }

    pub(super) fn apply_menu_bar(&self, menus: &[MacMenuSpec]) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let delegate: &ProtocolObject<dyn NSMenuDelegate> = ProtocolObject::from_ref(&*self.target);
        let our_target_ptr: *const AnyObject = Retained::as_ptr(&self.target).cast();

        // Fast path: reuse the existing top-level NSMenu bar and update ONLY changed submenus
        // in place so AppKit's Services / Window / Help registrations are never churned.
        let can_update_in_place = {
            let installed_ref = self.installed.borrow();
            installed_ref.as_ref().is_some_and(|inst| {
                inst.top_menus.len() == menus.len()
                    && inst
                        .top_menus
                        .iter()
                        .zip(menus)
                        .all(|((role, title, _), spec)| *role == spec.role && *title == spec.title)
                    && app.mainMenu().is_some_and(|cur| {
                        std::ptr::eq(Retained::as_ptr(&cur), Retained::as_ptr(&inst.main_menu))
                    })
            })
        };

        if can_update_in_place {
            let mut installed_ref = self.installed.borrow_mut();
            if let Some(ref mut inst) = *installed_ref {
                let services_ptr = inst.services_menu.as_deref().map(std::ptr::from_ref);
                for (menu_idx, spec) in menus.iter().enumerate() {
                    if inst.last_specs.get(menu_idx) == Some(spec) {
                        continue;
                    }
                    if spec.role == MacMenuRole::WindowsMenu {
                        // NEVER call `removeAllItems()` on `WindowsMenu`: doing so permanently
                        // wipes AppKit's auto-injected open-window list and Move & Resize / Tile
                        // Window items. Rebuild ONLY our owned `"Editor Tabs"` submenu in place.
                        if let Some(ref tabs_menu) = inst.editor_tabs_menu {
                            if let Some(tabs_spec) = spec.items.iter().find_map(|item| match item {
                                MacMenuItemSpec::Submenu(sub) if sub.title == "Editor Tabs" => {
                                    Some(sub)
                                }
                                _ => None,
                            }) {
                                clear_owned_menu_children(tabs_menu, our_target_ptr, services_ptr);
                                tabs_menu.removeAllItems();
                                tabs_menu
                                    .setAutoenablesItems(menu_uses_appkit_autoenable(tabs_spec));
                                let mut cmds = Vec::new();
                                let mut ignored_tabs = None;
                                let mut build_ctx = MenuBuildCtx {
                                    mtm,
                                    menu_idx,
                                    delegate,
                                    commands: &mut cmds,
                                    services_menu: &mut inst.services_menu,
                                    editor_tabs_menu: &mut ignored_tabs,
                                };
                                self.populate_menu_items(tabs_menu, tabs_spec, &mut build_ctx);
                                // Safety invariant: `WindowsMenu` contains only `SystemAction`
                                // items outside the `"Editor Tabs"` submenu, so `cmds` owns all
                                // tag-dispatched command indices under `menu_idx`.
                                debug_assert!(!spec
                                    .items
                                    .iter()
                                    .any(|i| matches!(i, MacMenuItemSpec::Command { .. })));
                                let mut guard = self.dispatch.lock();
                                if let Some(slot) = guard.menu_commands.get_mut(menu_idx) {
                                    *slot = cmds;
                                }
                            }
                        }
                        inst.last_specs[menu_idx] = spec.clone();
                        continue;
                    }
                    let existing_menu = &inst.top_menus[menu_idx].2;
                    clear_owned_menu_children(existing_menu, our_target_ptr, services_ptr);
                    existing_menu.removeAllItems();
                    existing_menu.setAutoenablesItems(menu_uses_appkit_autoenable(spec));
                    let mut cmds = Vec::new();
                    let mut ignored_tabs = None;
                    let mut build_ctx = MenuBuildCtx {
                        mtm,
                        menu_idx,
                        delegate,
                        commands: &mut cmds,
                        services_menu: &mut inst.services_menu,
                        editor_tabs_menu: &mut ignored_tabs,
                    };
                    self.populate_menu_items(existing_menu, spec, &mut build_ctx);
                    {
                        let mut guard = self.dispatch.lock();
                        if let Some(slot) = guard.menu_commands.get_mut(menu_idx) {
                            *slot = cmds;
                        }
                        if spec.role == MacMenuRole::AppMenu {
                            guard.quit_key_equivalent = extract_quit_key_equivalent(spec);
                        }
                    }
                    inst.last_specs[menu_idx] = spec.clone();
                }
                return;
            }
        }

        // Initial installation (or recovery if another subsystem replaced NSApp.mainMenu).
        if let Some(prev) = self.installed.borrow_mut().take() {
            let services_ptr = prev.services_menu.as_deref().map(std::ptr::from_ref);
            clear_owned_menu_tree(&prev.main_menu, our_target_ptr, services_ptr);
        }

        let menubar = NSMenu::new(mtm);
        let mut top_menus = Vec::with_capacity(menus.len());
        let mut all_commands = Vec::with_capacity(menus.len());
        let mut services_menu: Option<Retained<NSMenu>> = None;
        let mut editor_tabs_menu: Option<Retained<NSMenu>> = None;
        let mut windows_menu: Option<Retained<NSMenu>> = None;
        let mut help_menu: Option<Retained<NSMenu>> = None;
        let mut app_menu_ptr = 0usize;
        let mut view_menu_ptr = 0usize;
        let mut window_menu_ptr = 0usize;
        let mut quit_key_equivalent: Option<MacKeyEquivalent> = None;

        for (menu_idx, spec) in menus.iter().enumerate() {
            let top_item = NSMenuItem::new(mtm);
            let mut cmds = Vec::new();
            let mut build_ctx = MenuBuildCtx {
                mtm,
                menu_idx,
                delegate,
                commands: &mut cmds,
                services_menu: &mut services_menu,
                editor_tabs_menu: &mut editor_tabs_menu,
            };
            let submenu = self.build_menu(spec, &mut build_ctx);
            match spec.role {
                MacMenuRole::AppMenu => {
                    app_menu_ptr = Retained::as_ptr(&submenu) as usize;
                    quit_key_equivalent = extract_quit_key_equivalent(spec);
                }
                MacMenuRole::WindowsMenu => {
                    window_menu_ptr = Retained::as_ptr(&submenu) as usize;
                    windows_menu = Some(submenu.clone());
                }
                MacMenuRole::HelpMenu => {
                    help_menu = Some(submenu.clone());
                }
                MacMenuRole::Standard if spec.title == "View" => {
                    view_menu_ptr = Retained::as_ptr(&submenu) as usize;
                }
                MacMenuRole::Standard | MacMenuRole::ServicesMenu => {}
            }
            top_item.setSubmenu(Some(&submenu));
            menubar.addItem(&top_item);
            top_menus.push((spec.role, spec.title.clone(), submenu));
            all_commands.push(cmds);
        }

        {
            let mut guard = self.dispatch.lock();
            guard.menu_commands = all_commands;
            guard.app_menu_ptr = app_menu_ptr;
            guard.view_menu_ptr = view_menu_ptr;
            guard.window_menu_ptr = window_menu_ptr;
            guard.quit_key_equivalent = quit_key_equivalent;
        }

        if let Some(ref svc) = services_menu {
            app.setServicesMenu(Some(svc));
        }
        if let Some(ref win) = windows_menu {
            app.setWindowsMenu(Some(win));
        }
        if let Some(ref help) = help_menu {
            app.setHelpMenu(Some(help));
        }
        app.setMainMenu(Some(&menubar));

        *self.installed.borrow_mut() = Some(InstalledMenuBar {
            main_menu: menubar,
            top_menus,
            last_specs: menus.to_vec(),
            services_menu,
            editor_tabs_menu,
        });
    }

    fn build_menu(&self, spec: &MacMenuSpec, ctx: &mut MenuBuildCtx<'_>) -> Retained<NSMenu> {
        if spec.role == MacMenuRole::ServicesMenu {
            if let Some(existing_svc) = ctx.services_menu.as_ref() {
                return existing_svc.clone();
            }
            let title_ns = NSString::from_str(&spec.title);
            let menu = NSMenu::initWithTitle(ctx.mtm.alloc(), &title_ns);
            // Leave `Services` owned by AppKit (auto-enabled, no intercepting delegate).
            menu.setAutoenablesItems(true);
            *ctx.services_menu = Some(menu.clone());
            return menu;
        }

        let title_ns = NSString::from_str(&spec.title);
        let menu = NSMenu::initWithTitle(ctx.mtm.alloc(), &title_ns);
        menu.setAutoenablesItems(menu_uses_appkit_autoenable(spec));
        menu.setDelegate(Some(ctx.delegate));

        self.populate_menu_items(&menu, spec, ctx);
        menu
    }

    fn populate_menu_items(&self, menu: &NSMenu, spec: &MacMenuSpec, ctx: &mut MenuBuildCtx<'_>) {
        let mtm = ctx.mtm;
        for item_spec in &spec.items {
            match item_spec {
                MacMenuItemSpec::Separator => {
                    menu.addItem(&NSMenuItem::separatorItem(mtm));
                }
                MacMenuItemSpec::DisabledLabel(text) => {
                    let t = NSString::from_str(text);
                    let empty = NSString::from_str("");
                    // SAFETY: Standard `NSMenuItem` designated initializer with valid strings and no action.
                    let item = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            mtm.alloc(),
                            &t,
                            None,
                            &empty,
                        )
                    };
                    item.setEnabled(false);
                    menu.addItem(&item);
                }
                MacMenuItemSpec::Command {
                    title,
                    command,
                    key_equivalent,
                    checked,
                } => {
                    let cmd_idx = ctx.commands.len();
                    let Some(tag) = encode_menu_tag(ctx.menu_idx, cmd_idx) else {
                        continue;
                    };
                    ctx.commands.push(command.clone());

                    let t = NSString::from_str(title);
                    let ke_str = key_equivalent
                        .as_ref()
                        .map_or_else(|| NSString::from_str(""), |ke| NSString::from_str(&ke.key));
                    // SAFETY: `onTextCragMenuAction:` is implemented on `TextCragMenuTarget`.
                    let item = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            mtm.alloc(),
                            &t,
                            Some(sel!(onTextCragMenuAction:)),
                            &ke_str,
                        )
                    };
                    if let Some(ke) = key_equivalent {
                        item.setKeyEquivalentModifierMask(to_modifier_flags(ke));
                    }
                    item.setTag(tag);
                    // SAFETY: `self.target` outlives the menu bar and is cleared on `Drop`.
                    unsafe {
                        let target_obj: &AnyObject = &self.target;
                        item.setTarget(Some(target_obj));
                    }
                    item.setEnabled(true);
                    item.setState(if *checked {
                        NSControlStateValueOn
                    } else {
                        NSControlStateValueOff
                    });
                    menu.addItem(&item);
                }
                MacMenuItemSpec::SystemAction {
                    title,
                    selector,
                    key_equivalent,
                    enabled,
                } => {
                    let sel = match selector {
                        NativeSystemSelector::Hide => sel!(hide:),
                        NativeSystemSelector::HideOthers => sel!(hideOtherApplications:),
                        NativeSystemSelector::ShowAll => sel!(unhideAllApplications:),
                        NativeSystemSelector::Minimize => sel!(performMiniaturize:),
                        NativeSystemSelector::Zoom => sel!(performZoom:),
                        NativeSystemSelector::BringAllToFront => sel!(arrangeInFront:),
                        NativeSystemSelector::ToggleFullScreen => sel!(toggleFullScreen:),
                    };
                    let t = NSString::from_str(title);
                    let ke_str = key_equivalent
                        .as_ref()
                        .map_or_else(|| NSString::from_str(""), |ke| NSString::from_str(&ke.key));
                    // SAFETY: Standard AppKit responder chain selectors (`target == nil`).
                    let item = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            mtm.alloc(),
                            &t,
                            Some(sel),
                            &ke_str,
                        )
                    };
                    if let Some(ke) = key_equivalent {
                        item.setKeyEquivalentModifierMask(to_modifier_flags(ke));
                    }
                    item.setEnabled(*enabled);
                    menu.addItem(&item);
                }
                MacMenuItemSpec::Submenu(sub_spec) => {
                    let t = NSString::from_str(&sub_spec.title);
                    let empty = NSString::from_str("");
                    // SAFETY: Standard submenu container `NSMenuItem`.
                    let item = unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            mtm.alloc(),
                            &t,
                            None,
                            &empty,
                        )
                    };
                    let sub_menu = self.build_menu(sub_spec, ctx);
                    if spec.role == MacMenuRole::WindowsMenu && sub_spec.title == "Editor Tabs" {
                        *ctx.editor_tabs_menu = Some(sub_menu.clone());
                    }
                    item.setSubmenu(Some(&sub_menu));
                    item.setEnabled(true);
                    menu.addItem(&item);
                }
            }
        }
    }

    pub(super) fn drain_commands(&self, out: &mut Vec<MacMenuCommand>) {
        while let Ok(cmd) = self.rx.try_recv() {
            out.push(cmd);
        }
    }
}

fn to_modifier_flags(ke: &MacKeyEquivalent) -> NSEventModifierFlags {
    let mut flags = NSEventModifierFlags::empty();
    if ke.cmd {
        flags |= NSEventModifierFlags::Command;
    }
    if ke.shift {
        flags |= NSEventModifierFlags::Shift;
    }
    if ke.option {
        flags |= NSEventModifierFlags::Option;
    }
    if ke.control {
        flags |= NSEventModifierFlags::Control;
    }
    flags
}

/// Opaque, memory-safe handle to the root macOS `NSWindow` backed by an Objective-C zeroing weak
/// reference (`objc2::rc::Weak<NSWindow>`).
pub(crate) struct MacWindowHandle {
    window: Weak<NSWindow>,
}

/// Extracts a safe [`MacWindowHandle`] from an `eframe::CreationContext` on macOS.
pub(crate) fn extract_macos_window(cc: &eframe::CreationContext<'_>) -> Option<MacWindowHandle> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let _mtm = MainThreadMarker::new()?;
    let handle = cc.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let view_ptr = appkit.ns_view.as_ptr().cast::<NSView>();
    if view_ptr.is_null() {
        return None;
    }
    // SAFETY: `raw-window-handle` guarantees `ns_view` is a valid live `NSView` on the main thread.
    let ns_view: &NSView = unsafe { &*view_ptr };
    let window: Retained<NSWindow> = ns_view.window()?;
    Some(MacWindowHandle {
        window: Weak::from_retained(&window),
    })
}

impl MacWindowHandle {
    /// Applies macOS dark/light `NSAppearance`, tinted `NSWindow` background, and transparent
    /// unified titlebar chrome.
    pub(crate) fn sync_appearance(&self, bg_rgb: [u8; 3], dark_mode: bool) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let Some(window) = self.window.load() else {
            return;
        };
        let appearance_name = if dark_mode {
            // SAFETY: `NSAppearanceNameDarkAqua` is an AppKit static constant.
            unsafe { NSAppearanceNameDarkAqua }
        } else {
            // SAFETY: `NSAppearanceNameAqua` is an AppKit static constant.
            unsafe { NSAppearanceNameAqua }
        };
        if let Some(appearance) = NSAppearance::appearanceNamed(appearance_name) {
            window.setAppearance(Some(&appearance));
        }
        let bg = NSColor::colorWithSRGBRed_green_blue_alpha(
            f64::from(bg_rgb[0]) / 255.0,
            f64::from(bg_rgb[1]) / 255.0,
            f64::from(bg_rgb[2]) / 255.0,
            1.0,
        );
        window.setBackgroundColor(Some(&bg));
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setMovableByWindowBackground(false);
        // `setTitlebarSeparatorStyle:` requires macOS 11.0+; guard dynamically so Intel/universal
        // bundles targeting macOS 10.15 never raise an unrecognized-selector exception.
        if window.respondsToSelector(sel!(setTitlebarSeparatorStyle:)) {
            window.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
        }
    }

    /// Syncs the native macOS dirty-document indicator dot inside the red close traffic light.
    pub(crate) fn sync_document_edited(&self, edited: bool) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        if let Some(window) = self.window.load() {
            window.setDocumentEdited(edited);
        }
    }

    /// Syncs the native `NSWindow` title so Mission Control, Stage Manager, and the Window menu
    /// match the centered unified titlebar.
    pub(crate) fn set_title(&self, title: &str) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        if let Some(window) = self.window.load() {
            let title_ns = NSString::from_str(title);
            window.setTitle(&title_ns);
        }
    }

    /// Returns `true` when the macOS `NSWindow` is currently zoomed.
    pub(crate) fn is_zoomed(&self) -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        self.window.load().is_some_and(|w| w.isZoomed())
    }

    /// Returns `true` when the macOS `NSWindow` is currently minimized to the Dock.
    pub(crate) fn is_miniaturized(&self) -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        self.window.load().is_some_and(|w| w.isMiniaturized())
    }

    /// Starts a native macOS window drag only when the active `NSApplication` event is a left
    /// mouse down/drag event, avoiding `AppKit` exceptions on timer- or non-mouse-driven calls.
    ///
    /// Returns `true` when `performWindowDragWithEvent:` was invoked (in which case `AppKit` may
    /// consume `mouseUp:` without delivering a release event back to `winit`/`egui`).
    pub(crate) fn start_window_drag(&self) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(window) = self.window.load() else {
            return false;
        };
        let app = NSApplication::sharedApplication(mtm);
        let Some(ev) = app.currentEvent() else {
            return false;
        };
        if matches!(
            ev.r#type(),
            NSEventType::LeftMouseDown | NSEventType::LeftMouseDragged
        ) {
            window.performWindowDragWithEvent(&ev);
            return true;
        }
        false
    }

    /// Performs the user's configured macOS titlebar double-click action (`AppleActionOnDoubleClick`:
    /// `"Minimize"` -> `performMiniaturize:`, `"None"` -> no-op, default/`"Maximize"` -> `performZoom:`).
    pub(crate) fn perform_titlebar_double_click(&self) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        let Some(window) = self.window.load() else {
            return;
        };
        let defaults = NSUserDefaults::standardUserDefaults();
        let key = NSString::from_str("AppleActionOnDoubleClick");
        let pref = defaults.stringForKey(&key).map(|s| s.to_string());
        match parse_macos_double_click_action(pref.as_deref()) {
            MacTitlebarDoubleClickAction::Zoom => window.performZoom(None),
            MacTitlebarDoubleClickAction::Minimize => window.performMiniaturize(None),
            MacTitlebarDoubleClickAction::None => {}
        }
    }
}

/// Returns `true` when the primary (left) hardware mouse button is currently pressed according
/// to `NSEvent::pressedMouseButtons()`.
pub(crate) fn is_primary_mouse_button_down() -> bool {
    (NSEvent::pressedMouseButtons() & 1) != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::{Encode, Encoding};

    #[test]
    fn sel_slot_pointer_matches_exact_objc_sel_out_param_encoding() {
        assert_eq!(
            <*mut SelSlot as Encode>::ENCODING,
            Encoding::Pointer(&Encoding::Sel)
        );
        assert_eq!(size_of::<SelSlot>(), size_of::<Option<Sel>>());
        assert_eq!(align_of::<SelSlot>(), align_of::<Option<Sel>>());
    }
}
