//! External packers (Options > Packer > External packers): programs that pack or unpack formats
//! Catamaran doesn't write or know itself, such as Rar.exe. The user gives the command line for
//! each extension; it runs without a window, without a shell, and one at a time.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Splits a command line at spaces outside double quotes.
pub fn split_command(line: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let (mut quoted, mut open) = (false, false);
    for c in line.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                if !open {
                    out.push(String::new());
                }
                open = true;
            }
            ' ' | '\t' if !quoted => open = false,
            _ => {
                if !open {
                    out.push(String::new());
                }
                open = true;
                out.last_mut().expect("just added").push(c);
            }
        }
    }
    out
}

/// The program and its arguments: `%A` is the archive, `%L` a text file with the names to pack
/// (UTF-8, one a line), `%D` the folder to unpack into, `%%` a percent sign. The line is split
/// first, so names with spaces need no quotes in it.
pub fn expand(line: &str, archive: &str, list: &str, folder: &str) -> Result<Vec<String>, String> {
    let parts = split_command(line);
    if parts.first().is_none_or(|p| p.is_empty()) {
        return Err("No program is given for this format (Options > Packer)".into());
    }
    Ok(parts
        .iter()
        .map(|part| {
            let mut out = String::new();
            let mut chars = part.chars();
            while let Some(c) = chars.next() {
                match (c, chars.clone().next()) {
                    ('%', Some(k)) if "ALD%ald".contains(k) => {
                        chars.next();
                        out.push_str(match k.to_ascii_uppercase() {
                            'A' => archive,
                            'L' => list,
                            'D' => folder,
                            _ => "%",
                        });
                    }
                    _ => out.push(c),
                }
            }
            out
        })
        .collect())
}

/// The program and arguments that open `path` (Files > Internal Associations): `%1` stands for
/// the file; without it the file comes last.
pub fn open_with(line: &str, path: &str) -> Result<Vec<String>, String> {
    let mut parts = split_command(line);
    if parts.first().is_none_or(|p| p.is_empty()) {
        return Err("No program is given".into());
    }
    if parts.iter().any(|p| p.contains("%1")) {
        parts.iter_mut().for_each(|p| *p = p.replace("%1", path));
    } else {
        parts.push(path.into());
    }
    Ok(parts)
}

/// Runs the program in `cwd` until it ends. Err with its last output when it reports a failure;
/// Ok(false) when it was cancelled (and stopped).
pub fn run(args: &[String], cwd: &Path, cancel: &AtomicBool) -> Result<bool, String> {
    let (program, rest) = args.split_first().ok_or("No program is given")?;
    let mut cmd = Command::new(program);
    cmd.args(rest).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn().map_err(|e| format!("{program}: {e}"))?;
    let readers: Vec<_> = [
        child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|mut s| {
        // Only the end is kept: that is where the reason stands.
        std::thread::spawn(move || {
            let (mut kept, mut buf) = (Vec::new(), [0; 4096]);
            while let Ok(n @ 1..) = s.read(&mut buf) {
                kept.extend_from_slice(&buf[..n]);
                let extra = kept.len().saturating_sub(8192);
                kept.drain(..extra);
            }
            String::from_utf8_lossy(&kept).into_owned()
        })
    })
    .collect();
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(false);
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(format!("{program}: {e}")),
        }
    };
    let said: Vec<String> = readers.into_iter().map(|r| r.join().unwrap_or_default()).collect();
    if status.success() {
        return Ok(true);
    }
    let lines: Vec<&str> = said.iter().flat_map(|s| s.lines()).map(str::trim).filter(|l| !l.is_empty()).collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" / ");
    let code = status.code().map_or("it was stopped".into(), |c| format!("code {c}"));
    Err(if tail.is_empty() { format!("{program} failed ({code})") } else { format!("{program} failed ({code}): {tail}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_lines_are_split_before_names_go_in() {
        assert_eq!(split_command(r#""C:\Program Files\x.exe"  a -m5 "%A" """#), [r"C:\Program Files\x.exe", "a", "-m5", "%A", ""]);
        let args = expand(r#""C:\P F\rar.exe" a "%A" @%L 50%% %x"#, r"D:\my files\a.rar", r"C:\t\l.txt", "").unwrap();
        assert_eq!(args, [r"C:\P F\rar.exe", "a", r"D:\my files\a.rar", r"@C:\t\l.txt", "50%", "%x"]);
        assert!(expand("  ", "", "", "").is_err());
        assert_eq!(open_with(r#""C:\P F\e.exe" /n "%1""#, r"D:\a b.txt").unwrap(), [r"C:\P F\e.exe", "/n", r"D:\a b.txt"]);
        assert_eq!(open_with("notepad", r"D:\a b.txt").unwrap(), ["notepad", r"D:\a b.txt"]);
        assert!(open_with("", "x").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn reports_failure_and_cancel() {
        let cwd = std::env::temp_dir();
        let go = |line: &str, cancel: bool| run(&split_command(line), &cwd, &AtomicBool::new(cancel));
        assert_eq!(go("cmd.exe /c exit 0", false), Ok(true));
        let why = go(r#"cmd.exe /c "echo no such format& exit 3""#, false).unwrap_err();
        assert!(why.contains("code 3") && why.contains("no such format"), "{why}");
        assert_eq!(go("cmd.exe /c exit 0", true), Ok(false));
        assert!(go("no-such-program-here.exe", false).is_err());
    }
}
