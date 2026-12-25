mod commands;
mod terminal;
use std::{
    collections::HashMap,
    env, fs,
    io::{self, IsTerminal, Read},
    path::Path,
    process::{Command, ExitCode, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
type Res<T> = Result<T, String>;
const HELP: &str = r#"swctl · 拓轩交换机 KT-NOS 查询工具
  swctl "show ip int" "show vlan"
  swctl "show ip int; show vlan"
  swctl show int brief
  swctl -- show spanning-tree
  echo "show vlan; show lag" | swctl
  swctl trust

读取当前目录 .env 的 SW_HOST、SW_USER、SW_PASSWORD，默认 SW_PORT=22、SW_TIMEOUT=30 秒。
支持引号内换行或分号分隔。每批最多 64 条，共用一次登录，出错即停。
首次运行 swctl trust 核对 SSH 主机指纹。"#;
struct Config {
    host: String,
    port: u16,
    user: String,
    password: String,
    timeout: Duration,
}
fn parse(text: &str) -> Res<HashMap<String, String>> {
    let mut map = HashMap::new();
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| format!(".env line {}: expected KEY=value", i + 1))?;
        let v = v.trim();
        let value = if v.len() >= 2
            && (v.starts_with('"') || v.starts_with('\''))
            && v.as_bytes().first() == v.as_bytes().last()
        {
            &v[1..v.len() - 1]
        } else {
            v
        };
        if map
            .insert(k.trim().to_string(), value.to_string())
            .is_some()
        {
            return Err(format!(".env line {}: duplicate key", i + 1));
        }
    }
    Ok(map)
}
impl Config {
    fn load(trust: bool) -> Res<Self> {
        let map = match fs::read_to_string(".env") {
            Ok(s) => parse(&s)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => env::vars_os()
                .filter_map(|(k, v)| {
                    let k = k.into_string().ok()?;
                    k.starts_with("SW_")
                        .then(|| (k, v.to_string_lossy().into_owned()))
                })
                .collect(),
            Err(e) => return Err(format!(".env: {e}")),
        };
        let get = |k: &str, def: &str| map.get(k).cloned().unwrap_or_else(|| def.into());
        let host = get("SW_HOST", "");
        let user = get("SW_USER", "");
        let password = get("SW_PASSWORD", "");
        if host.is_empty()
            || host.starts_with('-')
            || !host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-_:".contains(&b))
        {
            return Err("Set SW_HOST in .env to the switch IP or hostname".into());
        }
        if user.is_empty()
            || !user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        {
            return Err("Set SW_USER in .env".into());
        }
        if (!trust && password.is_empty()) || password.chars().any(char::is_control) {
            return Err("Set a non-empty single-line SW_PASSWORD in .env".into());
        }
        let port = get("SW_PORT", "22")
            .parse::<u16>()
            .ok()
            .filter(|&n| n > 0)
            .ok_or("Invalid SW_PORT")?;
        let secs = get("SW_TIMEOUT", "30")
            .parse::<u64>()
            .ok()
            .filter(|n| (1..=3600).contains(n))
            .ok_or("SW_TIMEOUT must be 1..3600 seconds")?;
        Ok(Self {
            host,
            user,
            password,
            port,
            timeout: Duration::from_secs(secs),
        })
    }
    fn ssh(&self, trust: bool) -> Command {
        #[cfg(windows)]
        let exe = Path::new(&env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32/OpenSSH/ssh.exe");
        #[cfg(not(windows))]
        let exe = if Path::new("/usr/bin/ssh").is_file() {
            "/usr/bin/ssh"
        } else {
            "ssh"
        };
        let mut s = Command::new(exe);
        s.env_remove("SW_PASSWORD").args([
            "-F",
            "none",
            "-tt",
            "-o",
            "HostKeyAlgorithms=+ssh-rsa",
            "-o",
            "ConnectTimeout=8",
            "-o",
            "EscapeChar=none",
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "PasswordAuthentication=no",
            "-o",
            "KbdInteractiveAuthentication=no",
            "-o",
            "ControlPath=none",
            "-o",
            "UpdateHostKeys=no",
        ]);
        if trust || Path::new("known_hosts").exists() {
            s.args([
                "-o",
                "UserKnownHostsFile=./known_hosts",
                "-o",
                "GlobalKnownHostsFile=none",
            ]);
        }
        if trust {
            s.args(["-o", "StrictHostKeyChecking=ask"]);
        } else {
            s.args([
                "-o",
                "StrictHostKeyChecking=yes",
                "-o",
                "BatchMode=yes",
                "-o",
                "LogLevel=ERROR",
            ]);
        }
        s.args(["-p", &self.port.to_string(), "-l", &self.user, &self.host]);
        s
    }
}
fn run() -> Res<()> {
    let mut args: Vec<_> = env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), Some("-h" | "--help"))
        || (args.is_empty() && io::stdin().is_terminal())
    {
        println!("{HELP}");
        return Ok(());
    }
    if args == ["--version"] {
        println!("swctl {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let trust = args == ["trust"];
    if args.first().is_some_and(|s| s == "--") {
        args.remove(0);
    }
    if args.is_empty() && !io::stdin().is_terminal() {
        let mut input = String::new();
        io::stdin()
            .take(524289)
            .read_to_string(&mut input)
            .map_err(|e| e.to_string())?;
        if input.len() > 524288 {
            return Err("输入不能超过 512 KiB".into());
        }
        args.push(input);
    }
    let commands = commands::parse(&args)?;
    let config = Config::load(trust)?;
    let mut ssh = config.ssh(trust);
    if trust {
        eprintln!("Verify the SSH fingerprint before accepting. No CLI password will be sent.");
    }
    let mut child = ssh
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("OpenSSH client: {e}"))?;
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(32);
    thread::spawn(move || {
        let mut buf = [0; 4096];
        while let Ok(n) = output.read(&mut buf) {
            if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let result = terminal::execute(
        &config,
        &commands,
        &rx,
        &mut input,
        trust,
        &mut io::stdout().lock(),
    );
    drop(input);
    let _ = child.kill();
    let _ = child.wait();
    result?;
    if trust {
        println!("SSH host verified. No switch commands sent.");
        return Ok(());
    }
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("swctl: {e}");
            ExitCode::FAILURE
        }
    }
}
