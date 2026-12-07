use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

include!("src/brand/icon_gen.rs");

fn apply_no_window(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

fn find_rc_in_dir(dir: &Path, arch_dir: &str) -> Option<PathBuf> {
    let candidate = dir.join(arch_dir).join("rc.exe");
    if candidate.is_file() {
        return Some(candidate);
    }
    if arch_dir != "x64" {
        let fallback_x64 = dir.join("x64").join("rc.exe");
        if fallback_x64.is_file() {
            return Some(fallback_x64);
        }
    }
    None
}

fn find_rc_in_kits_bin(kits_bin: &Path, arch_dir: &str) -> Option<PathBuf> {
    if let Ok(entries) = fs::read_dir(kits_bin) {
        let mut versions: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        versions.reverse();
        for ver_dir in versions {
            if let Some(rc) = find_rc_in_dir(&ver_dir, arch_dir) {
                return Some(rc);
            }
        }
    }
    find_rc_in_dir(kits_bin, arch_dir)
}

fn find_windows_rc_exe() -> Option<PathBuf> {
    let mut probe = Command::new("rc.exe");
    probe.arg("/?");
    apply_no_window(&mut probe);
    if probe.output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }

    let arch_dir = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };

    if let Ok(sdk_dir) = env::var("WindowsSdkDir") {
        let sdk_dir = sdk_dir.trim();
        if !sdk_dir.is_empty() {
            let sdk_bin = Path::new(sdk_dir).join("bin");
            if let Ok(sdk_ver) = env::var("WindowsSDKVersion") {
                let ver = sdk_ver.trim().trim_end_matches(['\\', '/']);
                if !ver.is_empty() {
                    if let Some(rc) = find_rc_in_dir(&sdk_bin.join(ver), arch_dir) {
                        return Some(rc);
                    }
                }
            }
            if let Some(rc) = find_rc_in_kits_bin(&sdk_bin, arch_dir) {
                return Some(rc);
            }
        }
    }

    let mut kit_roots: Vec<PathBuf> = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(val) = env::var(var) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                if !kit_roots.contains(&p) {
                    kit_roots.push(p);
                }
            }
        }
    }
    if kit_roots.is_empty() {
        kit_roots.push(PathBuf::from(r"C:\Program Files (x86)"));
    }

    for root in kit_roots {
        let kits_bin = root.join("Windows Kits").join("10").join("bin");
        if let Some(rc) = find_rc_in_kits_bin(&kits_bin, arch_dir) {
            return Some(rc);
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=src/brand/icon_gen.rs");
    println!("cargo:rerun-if-changed=assets/brand/textcrag.rc");
    println!("cargo:rerun-if-env-changed=TARGET");
    if let Ok(build_target) = env::var("TARGET") {
        println!("cargo:rustc-env=TEXTCRAG_BUILD_TARGET={build_target}");
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let brand_dir = manifest_dir.join("assets").join("brand");
    let rc_path = brand_dir.join("textcrag.rc");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    for var in [
        "WindowsSdkDir",
        "WindowsSDKVersion",
        "ProgramFiles(x86)",
        "ProgramFiles",
    ] {
        println!("cargo:rerun-if-env-changed={var}");
    }

    let Some(rc_exe) = find_windows_rc_exe() else {
        println!(
            "cargo:warning=Windows rc.exe not found; skipping executable icon resource embedding."
        );
        return;
    };

    let Ok(out_dir_str) = env::var("OUT_DIR") else {
        return;
    };
    let out_dir = PathBuf::from(out_dir_str);
    let out_ico = out_dir.join("textcrag.ico");
    let out_rc = out_dir.join("textcrag.rc");
    let res_path = out_dir.join("textcrag.res");

    // Generate the canonical 8-size Windows 11 HiDPI .ico into OUT_DIR without mutating source files
    let ico_bytes = encode_brand_ico(&[16, 20, 24, 32, 40, 48, 64, 256]);
    if let Err(err) = fs::write(&out_ico, &ico_bytes) {
        println!("cargo:warning=Could not write {}: {err}", out_ico.display());
        return;
    }
    if let Err(err) = fs::copy(&rc_path, &out_rc) {
        println!(
            "cargo:warning=Could not copy {} to {}: {err}",
            rc_path.display(),
            out_rc.display()
        );
        return;
    }

    let mut rc_cmd = Command::new(&rc_exe);
    rc_cmd
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&out_rc)
        .current_dir(&out_dir);
    apply_no_window(&mut rc_cmd);
    match rc_cmd.output() {
        Ok(out) if out.status.success() && res_path.is_file() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let stdout = String::from_utf8_lossy(&out.stdout);
            println!(
                "cargo:warning=rc.exe failed (status {:?}): {} {}",
                out.status.code(),
                stdout.trim(),
                stderr.trim()
            );
        }
        Err(err) => {
            println!("cargo:warning=Failed to execute rc.exe: {err}");
        }
    }
}
