use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../docs/assets/StreamVault.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let Some(repo_root) = manifest_dir.parent().and_then(Path::parent) else {
        return;
    };
    let ico_path = repo_root
        .join("docs")
        .join("assets")
        .join("StreamVault.ico");
    if !ico_path.is_file() {
        println!(
            "cargo:warning=StreamVault icon not found at {}",
            ico_path.display()
        );
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_path = out_dir.join("streamvault.rc");
    let escaped_ico = ico_path.to_string_lossy().replace('\\', "\\\\");
    let rc_content = format!("1 ICON \"{escaped_ico}\"\n");
    fs::write(&rc_path, rc_content).expect("failed to write streamvault.rc");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_else(|_| "x86_64".into());
    let in_ci = env::var_os("CI").is_some();

    if target_env == "msvc" {
        let res_path = out_dir.join("streamvault.res");
        let Some(rc_exe) = find_msvc_rc(&target_arch) else {
            if in_ci {
                panic!("Windows SDK rc.exe not found in CI; cannot embed StreamVault.ico");
            }
            println!("cargo:warning=Windows SDK rc.exe not found; skipping PE icon embedding");
            return;
        };

        let output = Command::new(&rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .output()
            .unwrap_or_else(|e| panic!("failed to spawn {}: {e}", rc_exe.display()));

        if !output.status.success() || !res_path.is_file() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            let msg = format!(
                "rc.exe ({}) failed (status={}): {stdout} {stderr}",
                rc_exe.display(),
                output.status
            );
            if in_ci {
                panic!("{msg}");
            }
            println!("cargo:warning={msg}");
            return;
        }

        println!(
            "cargo:rustc-link-arg-bin=StreamVault={}",
            res_path.display()
        );
    } else if target_env == "gnu" {
        let obj_path = out_dir.join("streamvault.o");
        let candidates = ["windres", "x86_64-w64-mingw32-windres", "llvm-windres"];
        for tool in candidates {
            if let Ok(status) = Command::new(tool)
                .args(["-O", "coff", "-i"])
                .arg(&rc_path)
                .arg("-o")
                .arg(&obj_path)
                .status()
            {
                if status.success() && obj_path.is_file() {
                    println!(
                        "cargo:rustc-link-arg-bin=StreamVault={}",
                        obj_path.display()
                    );
                    return;
                }
            }
        }
        println!("cargo:warning=windres not found on GNU toolchain; skipping PE icon embedding");
    }
}

fn find_msvc_rc(target_arch: &str) -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }

    let sdk_arch = match target_arch {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };

    let mut roots = Vec::new();
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Ok(base) = env::var(var) {
            roots.push(
                PathBuf::from(base)
                    .join("Windows Kits")
                    .join("10")
                    .join("bin"),
            );
        }
    }

    let mut versioned: Vec<(Vec<u32>, PathBuf)> = Vec::new();
    for root in &roots {
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let candidate = path.join(sdk_arch).join("rc.exe");
            if candidate.is_file() {
                let name = entry.file_name().to_string_lossy().to_string();
                let parts: Vec<u32> = name
                    .split('.')
                    .filter_map(|p| p.parse::<u32>().ok())
                    .collect();
                versioned.push((parts, candidate));
            }
        }
    }

    versioned.sort_by(|a, b| b.0.cmp(&a.0));
    if let Some((_, best)) = versioned.into_iter().next() {
        return Some(best);
    }

    for root in &roots {
        let candidate = root.join(sdk_arch).join("rc.exe");
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}
