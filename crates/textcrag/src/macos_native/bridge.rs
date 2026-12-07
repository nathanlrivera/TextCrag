//! macOS `AppKit` bridge (`NSApp.mainMenu` + `NSWindow` appearance/chrome sync).

use super::model::{
    MacKeyEquivalent, MacMenuCommand, MacMenuItemSpec, MacMenuRole, MacMenuSpec,
    NativeSystemSelector,
};
use crossbeam_channel::{Receiver, Sender};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua,
    NSApplication, NSColor, NSControlStateValueOff, NSControlStateValueOn, NSEvent,
    NSEventModifierFlags, NSMenu, NSMenuDelegate, NSMenuItem, NSView, NSWindow,
    NSWindowTitleVisibility,
};
use objc2_foundation::{MainThreadMarker, NSInteger, NSObject, NSObjectProtocol, NSString};
use parking_lot::Mutex;
use std::sync::Arc;

struct DispatchTable {
    commands: Vec<MacMenuCommand>,
    tx: Sender<MacMenuCommand>,
    egui_ctx: egui::Context,
    quit_tag: Option<NSInteger>,
}

struct TargetIvars {
    dispatch: Arc<Mutex<DispatchTable>>,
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
        fn on_textcrag_menu_action(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            let guard = self.ivars().dispatch.lock();
            if let Ok(idx) = usize::try_from(tag) {
                if let Some(cmd) = guard.commands.get(idx).cloned() {
                    let _ = guard.tx.send(cmd);
                    guard.egui_ctx.request_repaint();
                }
            }
        }

        #[unsafe(method(onTextCragQuitAction:))]
        fn on_textcrag_quit_action(&self, _sender: Option<&AnyObject>) {
            let guard = self.ivars().dispatch.lock();
            if let Some(tag) = guard.quit_tag {
                if let Ok(idx) = usize::try_from(tag) {
                    if let Some(cmd) = guard.commands.get(idx).cloned() {
                        let _ = guard.tx.send(cmd);
                        guard.egui_ctx.request_repaint();
                        return;
                    }
                }
            }
            let _ = guard
                .tx
                .send(MacMenuCommand::Action(crag_core::ActionId::ExitApp));
            guard.egui_ctx.request_repaint();
        }

        /// Intercepts only reserved macOS OS-level menu chords (`Cmd+H`, `Opt+Cmd+H`,
        /// `Cmd+Q`, `Cmd+M`, `Ctrl+Cmd+F`) and passes all other key equivalents straight
        /// through to `winit` -> `egui` so TextEdit editing chords, context-scoped keymaps,
        /// and Settings shortcut recording never collide with `NSMenu`.
        #[unsafe(method(menuHasKeyEquivalent:forEvent:target:action:))]
        unsafe fn menu_has_key_equivalent(
            &self,
            menu: &NSMenu,
            event: &NSEvent,
            target: *mut *mut AnyObject,
            action: *mut *const std::ffi::c_void,
        ) -> Bool {
            // SAFETY: AppKit passes valid out-pointers for `target` and `action` (`SEL*`,
            // ABI-identical to `Option<Sel>`).
            unsafe {
                if !target.is_null() {
                    *target = std::ptr::null_mut();
                }
                if !action.is_null() {
                    *action = std::ptr::null();
                }
            }

            let title = menu.title().to_string();
            let Some(chars_ns) = event.charactersIgnoringModifiers() else {
                return Bool::NO;
            };
            let key = chars_ns.to_string().to_ascii_lowercase();
            let mods = event.modifierFlags()
                & (NSEventModifierFlags::Command
                    | NSEventModifierFlags::Shift
                    | NSEventModifierFlags::Option
                    | NSEventModifierFlags::Control);

            let cmd_only = mods == NSEventModifierFlags::Command;
            let opt_cmd = mods == (NSEventModifierFlags::Option | NSEventModifierFlags::Command);
            let ctrl_cmd = mods == (NSEventModifierFlags::Control | NSEventModifierFlags::Command);

            if title == crate::brand::APP_NAME {
                if cmd_only && key == "h" {
                    // SAFETY: Out-pointer checked non-null; `SEL` has identical ABI to `Option<Sel>`.
                    unsafe {
                        if !action.is_null() {
                            action.cast::<Option<Sel>>().write(Some(sel!(hide:)));
                        }
                    }
                    return Bool::YES;
                }
                if opt_cmd && key == "h" {
                    // SAFETY: Out-pointer checked non-null.
                    unsafe {
                        if !action.is_null() {
                            action
                                .cast::<Option<Sel>>()
                                .write(Some(sel!(hideOtherApplications:)));
                        }
                    }
                    return Bool::YES;
                }
                if cmd_only && key == "q" {
                    // SAFETY: `self` outlives the menu bar and implements `onTextCragQuitAction:`.
                    unsafe {
                        if !target.is_null() {
                            *target = (self as *const Self as *mut Self).cast();
                        }
                        if !action.is_null() {
                            action
                                .cast::<Option<Sel>>()
                                .write(Some(sel!(onTextCragQuitAction:)));
                        }
                    }
                    return Bool::YES;
                }
            } else if title == "Window" && cmd_only && key == "m" {
                // SAFETY: Out-pointer checked non-null.
                unsafe {
                    if !action.is_null() {
                        action
                            .cast::<Option<Sel>>()
                            .write(Some(sel!(performMiniaturize:)));
                    }
                }
                return Bool::YES;
            } else if title == "View" && ctrl_cmd && key == "f" {
                // SAFETY: Out-pointer checked non-null.
                unsafe {
                    if !action.is_null() {
                        action
                            .cast::<Option<Sel>>()
                            .write(Some(sel!(toggleFullScreen:)));
                    }
                }
                return Bool::YES;
            }

            Bool::NO
        }
    }
);

impl TextCragMenuTarget {
    fn new(mtm: MainThreadMarker, dispatch: Arc<Mutex<DispatchTable>>) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(TargetIvars { dispatch });
        // SAFETY: `NSObject`'s designated initializer `init` is always valid on an allocated subclass.
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) struct MacMenuBridge {
    target: Retained<TextCragMenuTarget>,
    dispatch: Arc<Mutex<DispatchTable>>,
    rx: Receiver<MacMenuCommand>,
}

impl MacMenuBridge {
    pub(super) fn new(egui_ctx: egui::Context) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let (tx, rx) = crossbeam_channel::unbounded();
        let dispatch = Arc::new(Mutex::new(DispatchTable {
            commands: Vec::new(),
            tx,
            egui_ctx,
            quit_tag: None,
        }));
        let target = TextCragMenuTarget::new(mtm, Arc::clone(&dispatch));
        Some(Self {
            target,
            dispatch,
            rx,
        })
    }

    pub(super) fn apply_menu_bar(&self, menus: &[MacMenuSpec]) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        let menubar = NSMenu::new(mtm);
        let delegate: &ProtocolObject<dyn NSMenuDelegate> = ProtocolObject::from_ref(&*self.target);

        let mut new_commands = Vec::new();
        let mut quit_tag = None;
        let mut services_menu: Option<Retained<NSMenu>> = None;
        let mut windows_menu: Option<Retained<NSMenu>> = None;
        let mut help_menu: Option<Retained<NSMenu>> = None;

        for spec in menus {
            let top_item = NSMenuItem::new(mtm);
            let submenu = self.build_menu(
                mtm,
                spec,
                delegate,
                &mut new_commands,
                &mut quit_tag,
                &mut services_menu,
            );
            match spec.role {
                MacMenuRole::WindowsMenu => windows_menu = Some(submenu.clone()),
                MacMenuRole::HelpMenu => help_menu = Some(submenu.clone()),
                MacMenuRole::Standard | MacMenuRole::AppMenu | MacMenuRole::ServicesMenu => {}
            }
            top_item.setSubmenu(Some(&submenu));
            menubar.addItem(&top_item);
        }

        {
            let mut guard = self.dispatch.lock();
            guard.commands = new_commands;
            guard.quit_tag = quit_tag;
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
    }

    fn build_menu(
        &self,
        mtm: MainThreadMarker,
        spec: &MacMenuSpec,
        delegate: &ProtocolObject<dyn NSMenuDelegate>,
        commands: &mut Vec<MacMenuCommand>,
        quit_tag: &mut Option<NSInteger>,
        services_menu: &mut Option<Retained<NSMenu>>,
    ) -> Retained<NSMenu> {
        let title_ns = NSString::from_str(&spec.title);
        let menu = NSMenu::initWithTitle(mtm.alloc(), &title_ns);
        menu.setAutoenablesItems(false);
        menu.setDelegate(Some(delegate));

        if spec.role == MacMenuRole::ServicesMenu {
            *services_menu = Some(menu.clone());
        }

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
                    let tag = commands.len() as NSInteger;
                    if matches!(
                        command,
                        MacMenuCommand::Action(crag_core::ActionId::ExitApp)
                    ) {
                        *quit_tag = Some(tag);
                    }
                    commands.push(command.clone());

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
                    // SAFETY: `self.target` outlives the menu bar and implements `onTextCragMenuAction:`.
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
                    item.setEnabled(true);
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
                    let sub_menu =
                        self.build_menu(mtm, sub_spec, delegate, commands, quit_tag, services_menu);
                    item.setSubmenu(Some(&sub_menu));
                    item.setEnabled(true);
                    menu.addItem(&item);
                }
            }
        }
        menu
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

/// Extracts the raw `NSWindow` pointer from an `eframe::CreationContext` on macOS.
pub(super) fn extract_macos_window_impl(cc: &eframe::CreationContext<'_>) -> Option<usize> {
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
    Some(Retained::as_ptr(&window) as usize)
}

/// Applies macOS dark/light `NSAppearance`, tinted `NSWindow` background, and transparent
/// unified titlebar chrome matching `TextCrag`'s active theme.
pub(super) fn sync_macos_window_appearance_impl(
    ns_window_ptr: usize,
    bg_rgb: [u8; 3],
    dark_mode: bool,
) {
    if ns_window_ptr == 0 || MainThreadMarker::new().is_none() {
        return;
    }
    // SAFETY: `ns_window_ptr` was extracted from the live root `NSWindow` and we are on the main thread.
    let window: &NSWindow = unsafe { &*(ns_window_ptr as *const NSWindow) };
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
}

/// Syncs the native macOS dirty-document dot inside the red close traffic light.
pub(super) fn sync_macos_document_edited_impl(ns_window_ptr: usize, edited: bool) {
    if ns_window_ptr == 0 || MainThreadMarker::new().is_none() {
        return;
    }
    // SAFETY: `ns_window_ptr` refers to the live root `NSWindow` on the main thread.
    let window: &NSWindow = unsafe { &*(ns_window_ptr as *const NSWindow) };
    window.setDocumentEdited(edited);
}

/// Performs standard macOS window zoom (triggered on unified titlebar double-click).
pub(super) fn perform_macos_window_zoom_impl(ns_window_ptr: usize) {
    if ns_window_ptr == 0 || MainThreadMarker::new().is_none() {
        return;
    }
    // SAFETY: `ns_window_ptr` refers to the live root `NSWindow` on the main thread.
    let window: &NSWindow = unsafe { &*(ns_window_ptr as *const NSWindow) };
    window.performZoom(None);
}
