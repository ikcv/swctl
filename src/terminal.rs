use super::{Config, Res};
use std::{
    io::Write,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};
#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Start,
    User,
    Password,
    Command,
}
#[derive(Default)]
struct Screen {
    lines: Vec<String>,
    line: String,
    esc: u8,
    back: bool,
}
impl Screen {
    fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if self.esc == 1 {
                self.esc = if b == b'[' { 2 } else { 0 };
                continue;
            }
            if self.esc == 2 {
                if (0x40..=0x7e).contains(&b) {
                    self.esc = 0;
                }
                continue;
            }
            match b {
                27 => self.esc = 1,
                b'\n' => {
                    self.lines.push(std::mem::take(&mut self.line));
                    self.back = false;
                }
                b'\r' => self.back = true,
                8 => {
                    self.line.pop();
                }
                b'\t' | 32..=255 => {
                    if self.back {
                        self.line.clear();
                        self.back = false;
                    }
                    self.line.push(b as char)
                }
                _ => {}
            }
        }
    }
    fn result(self, cmd: &str) -> String {
        let mut lines = self
            .lines
            .into_iter()
            .skip_while(|line| line.trim().is_empty())
            .peekable();
        if lines.peek().is_some_and(|l| l.trim() == cmd) {
            lines.next();
        }
        let raw = lines
            .map(|s| s.trim_end().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        let bytes: Vec<u8> = raw.trim_matches('\n').chars().map(|c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}
pub fn failed(s: &str) -> bool {
    s.lines().any(|l| {
        let l = l.trim().to_ascii_lowercase();
        [
            "unknown command",
            "invalid command",
            "invalid input",
            "incomplete command",
            "ambiguous command",
            "% error",
            "% invalid",
            "% unknown",
            "% incomplete",
            "% ambiguous",
            "% unrecognized",
            "error:",
        ]
        .iter()
        .any(|p| l.starts_with(p))
    })
}
fn send(w: &mut impl Write, s: &str) -> Res<()> {
    w.write_all(s.as_bytes())
        .and_then(|_| w.flush())
        .map_err(|_| "SSH input closed".into())
}
fn prompt(l: &str) -> bool {
    l.ends_with(['#', '>']) && l.len() < 128 && !l.contains(char::is_whitespace)
}
pub fn execute(
    c: &Config,
    commands: &[String],
    rx: &Receiver<Vec<u8>>,
    w: &mut impl Write,
    trust: bool,
    output: &mut impl Write,
) -> Res<()> {
    let mut index = 0;
    let mut stage = Phase::Start;
    let mut term = Screen::default();
    let mut expected = String::new();
    let mut end = Instant::now()
        + if trust {
            Duration::from_secs(90)
        } else {
            c.timeout
        };
    let mut total = 0;
    let mut enter = false;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("Timed out waiting for device prompt".into());
        }
        let welcome = stage == Phase::Start && !enter && term.line.contains("Press <Enter>");
        let wait = if welcome {
            left.min(Duration::from_secs(2))
        } else {
            left
        };
        match rx.recv_timeout(wait) {
            Ok(b) => {
                if trust {
                    return Ok(());
                }
                total += b.len();
                if total > 8 * 1024 * 1024 {
                    return Err("Response exceeded 8 MiB".into());
                }
                term.feed(&b)
            }
            Err(RecvTimeoutError::Timeout) if welcome => {
                send(w, "\r")?;
                enter = true;
                continue;
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err("Timed out waiting for device prompt".into())
            }
            Err(_) => {
                return Err(
                    "SSH session closed before the expected prompt. Check host key and SSH access."
                        .into(),
                )
            }
        }
        let line = term.line.trim();
        let lower = line.to_ascii_lowercase();
        if stage == Phase::Command {
            if line == expected {
                let cmd = &commands[index];
                let text = term.result(cmd);
                if failed(&text) {
                    if commands.len() == 1 {
                        return Err(text);
                    }
                    return Err(format!(
                        "第 {}/{} 条命令失败，已停止后续查询\n{text}",
                        index + 1,
                        commands.len()
                    ));
                }
                if commands.len() > 1 {
                    writeln!(
                        output,
                        "{}=== {} ===",
                        if index == 0 { "" } else { "\n" },
                        cmd
                    )
                    .map_err(|e| e.to_string())?;
                }
                if !text.is_empty() {
                    writeln!(output, "{text}").map_err(|e| e.to_string())?;
                }
                output.flush().map_err(|e| e.to_string())?;
                index += 1;
                if index == commands.len() {
                    return Ok(());
                }
                term = Screen::default();
                total = 0;
                end = Instant::now() + c.timeout;
                send(w, &format!("{}\r", commands[index]))?;
                continue;
            }
            if lower.contains("--more--")
                || lower.contains("-- more --")
                || lower.contains("<space>") && lower.contains("next")
                || lower == "more:"
            {
                term.line.clear();
                send(w, " ")?;
            }
            continue;
        }
        if lower.ends_with("username:") || lower.ends_with("login:") {
            if stage != Phase::Start {
                return Err("Login rejected; no retries".into());
            }
            send(w, &format!("{}\r", c.user))?;
            stage = Phase::User;
        } else if lower.ends_with("password:") {
            if stage != Phase::User {
                return Err("Unexpected password prompt; stopped".into());
            }
            send(w, &format!("{}\r", c.password))?;
            stage = Phase::Password;
        } else if lower.contains("authentication failed") || lower.contains("login incorrect") {
            return Err("Login rejected; no retries".into());
        } else if prompt(line) && stage == Phase::Password {
            expected = line.to_string();
            end = Instant::now() + c.timeout;
            total = 0;
            send(w, &format!("{}\r", commands[index]))?;
            stage = Phase::Command;
        } else {
            continue;
        }
        term = Screen::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run_batch(parts: &[&str], cmds: &[&str]) -> (Res<()>, String, String) {
        let c = Config {
            host: String::new(),
            user: "guest".into(),
            password: "fixture".into(),
            port: 22,
            timeout: Duration::from_secs(1),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        for p in parts {
            tx.send(p.as_bytes().to_vec()).unwrap()
        }
        drop(tx);
        let mut v = vec![];
        let mut result = vec![];
        let names: Vec<_> = cmds.iter().map(|s| s.to_string()).collect();
        let r = execute(&c, &names, &rx, &mut v, false, &mut result);
        (
            r,
            String::from_utf8(v).unwrap(),
            String::from_utf8(result).unwrap(),
        )
    }
    fn replay(parts: &[&str]) -> (Res<String>, String) {
        let (status, sent, text) = run_batch(parts, &["show vlan"]);
        (status.map(|_| text.trim_end().to_owned()), sent)
    }
    #[test]
    fn batch_one_login() {
        let (r, sent, out) = run_batch(
            &[
                "Username:",
                "Password:",
                "***\r\nSW# ",
                "show ip int\r\nUP\r\nSW# ",
                "show vlan\r\nvlan 1\r\n--More--",
                "\rvlan 2\r\nSW# ",
            ],
            &["show ip int", "show vlan"],
        );
        r.unwrap();
        assert_eq!(sent, "guest\rfixture\rshow ip int\rshow vlan\r ");
        assert_eq!(
            out,
            "=== show ip int ===\nUP\n\n=== show vlan ===\nvlan 1\nvlan 2\n"
        )
    }
    #[test]
    fn batch_stops_on_error() {
        let (r, sent, out) = run_batch(
            &[
                "Username:",
                "Password:",
                "SW#",
                "show vlan\r\nvlan 1\r\nSW#",
                "show bad\r\nUnknown command\r\nSW#",
            ],
            &["show vlan", "show bad", "show lag"],
        );
        assert!(r.unwrap_err().contains("2/3"));
        assert!(!sent.contains("show lag"));
        assert_eq!(out, "=== show vlan ===\nvlan 1\n");
    }
    #[test]
    fn split_and_paged() {
        let (r, out) = replay(&[
            "Welcome\r\nUser",
            "name: ",
            "Pass",
            "word: ",
            "*****\r\nSwitch# ",
            "show vlan\r\nvlan 1\r\n--Mo",
            "re--",
            "\r        \rvlan 34\r\nSwi",
            "tch# ",
        ]);
        assert_eq!(r.unwrap(), "vlan 1\nvlan 34");
        assert_eq!(out, "guest\rfixture\rshow vlan\r ")
    }
    #[test]
    fn no_retries() {
        let (r, out) = replay(&[
            "Username:",
            "Password:",
            "% Authentication Failed\r\nUsername:",
        ]);
        assert!(r.is_err());
        assert_eq!(out, "guest\rfixture\r")
    }
    #[test]
    fn never_start_with_password() {
        let (r, out) = replay(&["Password:"]);
        assert!(r.is_err() && out.is_empty());
    }
    #[test]
    fn cli_error() {
        assert!(failed("  % Invalid input detected"));
        assert!(failed("Unknown command"));
        assert!(!failed("SSH Status : enable"))
    }
    #[test]
    fn env_literal() {
        let m = crate::parse("\u{feff}SW_PASSWORD='a=$# b'\r\n").unwrap();
        assert_eq!(m["SW_PASSWORD"], "a=$# b");
        assert!(crate::parse("K=1\nK=2").is_err())
    }
}
