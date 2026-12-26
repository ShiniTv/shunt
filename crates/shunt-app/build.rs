use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../../assets/shunt.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    if !ico_path.is_file() {
        println!(
            "cargo:warning=assets/shunt.ico not found; building without embedded icon"
        );
        return;
    }

    let canonical = fs::canonicalize(&ico_path).unwrap_or(ico_path);
    // Strip Windows extended-length prefix (\\?\) which rc.exe does not accept.
    let ico_str = canonical
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("shunt.rc");
    let res_path = out_dir.join("shunt.res");

    let rc_content = format!("1 ICON \"{ico_str}\"\r\n");
    fs::write(&rc_path, rc_content).expect("failed to write shunt.rc");

    let rc_exe = find_rc_exe().unwrap_or_else(|| PathBuf::from("rc.exe"));
    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status();

    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bins={}", res_path.display());
        }
        Ok(s) => {
            println!("cargo:warning=rc.exe exited with {s}; continuing without embedded icon");
        }
        Err(err) => {
            println!("cargo:warning=rc.exe not available ({err}); continuing without embedded icon");
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(path) = Command::new("where").arg("rc.exe").output() {
        if path.status.success() {
            if let Some(first) = String::from_utf8_lossy(&path.stdout).lines().next() {
                let p = PathBuf::from(first.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}
