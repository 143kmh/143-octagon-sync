//! Opt-in per-user Windows startup. The Run entry contains only our executable
//! path and an argument, never an account token or game folder.
use std::{env, ffi::{c_void, OsStr, OsString}, os::windows::{ffi::{OsStrExt, OsStringExt}, process::CommandExt}, path::Path, process::Command};
const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "143 Octagon Sync";
const BACKGROUND: &str = " --background";

fn reg() -> Option<Command> {
    let system = std::path::PathBuf::from(env::var_os("SystemRoot")?).join("System32").join("reg.exe");
    if !system.is_absolute() { return None; }
    let mut cmd = Command::new(system);
    cmd.creation_flags(0x08000000);
    Some(cmd)
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(key: *mut c_void, subkey: *const u16, name: *const u16,
        flags: u32, value_type: *mut u32, data: *mut c_void, bytes: *mut u32) -> i32;
}
fn query() -> Option<OsString> {
    let key: Vec<_> = KEY.encode_utf16().chain(Some(0)).collect();
    let name: Vec<_> = NAME.encode_utf16().chain(Some(0)).collect();
    let mut data = [0u16; 261];
    let mut bytes = std::mem::size_of_val(&data) as u32;
    // SAFETY: both input strings are NUL terminated and valid for the call;
    // data is writable for exactly the byte count passed. The predefined
    // handle is HKEY_CURRENT_USER (sign-extended from Win32's LONG constant).
    let code = unsafe { RegGetValueW(0x8000_0001u32 as i32 as isize as *mut c_void,
        key.as_ptr(), name.as_ptr(), 2, std::ptr::null_mut(), data.as_mut_ptr().cast(), &mut bytes) };
    if code != 0 || bytes as usize > std::mem::size_of_val(&data) || bytes % 2 != 0 { return None; }
    let wide = &data[..bytes as usize / 2];
    Some(OsString::from_wide(&wide[..wide.iter().position(|x| *x == 0)?]))
}
pub fn enabled() -> bool { query().is_some() }

fn quoted_exe(exe: &Path) -> OsString {
    let mut quoted = OsString::from("\"");
    quoted.push(exe);
    quoted.push("\"");
    quoted
}
fn startup_value(exe: &Path) -> Option<OsString> {
    if !exe.is_absolute() { return None; }
    let mut value = quoted_exe(exe);
    value.push(BACKGROUND);
    // The Windows Run value is limited to a 260-character command line.
    (value.encode_wide().count() < 260).then_some(value)
}
fn is_legacy_value(value: &OsStr, exe: &Path) -> bool {
    value == quoted_exe(exe)
}
pub fn migrate_legacy() {
    // Only upgrade a value already opted in for this exact binary. An absent
    // entry or a different portable installation is left alone.
    if let (Ok(exe), Some(value)) = (env::current_exe(), query()) {
        if is_legacy_value(&value, &exe) {
            let _ = set(true);
        }
    }
}
pub fn set(enable: bool) -> bool {
    let Some(mut cmd) = reg() else { return false };
    if enable {
        let Some(value) = env::current_exe().ok().and_then(|p| startup_value(&p)) else { return false };
        cmd.args(["add", KEY, "/v", NAME, "/t", "REG_SZ", "/d"]).arg(value).arg("/f");
    } else {
        cmd.args(["delete", KEY, "/v", NAME, "/f"]);
    }
    cmd.output().is_ok_and(|r| r.status.success()) && enabled() == enable
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_line_quotes_the_exe_and_contains_only_background_argument() {
        let exe = Path::new(r"C:\Users\Test\143 Octagon Sync\octagon-sync.exe");
        assert_eq!(startup_value(exe).unwrap(), r#""C:\Users\Test\143 Octagon Sync\octagon-sync.exe" --background"#);
        assert!(startup_value(Path::new("relative.exe")).is_none());
        let long = format!(r"C:\{}\octagon-sync.exe", "x".repeat(240));
        assert!(startup_value(Path::new(&long)).is_none());
    }
    #[test]
    fn migration_matches_only_the_current_exe_without_arguments() {
        let exe = Path::new(r"C:\Игры Sync\octagon-sync.exe");
        assert!(is_legacy_value(OsStr::new(r#""C:\Игры Sync\octagon-sync.exe""#),exe));
        assert!(!is_legacy_value(OsStr::new(r#""C:\other\octagon-sync.exe""#),exe));
        assert!(!is_legacy_value(&startup_value(exe).unwrap(),exe));
        assert!(!is_legacy_value(OsStr::new(""),exe));
    }
}
