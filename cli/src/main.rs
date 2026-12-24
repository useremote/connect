//! remote-connect: Remote Connect from a terminal. It asks the running app over a local pipe (pipe.rs), which does what
//! the window's buttons do by the same rules (../src/commands.rs). `--json` prints one JSON object instead of text.
#[cfg(windows)]
fn main() {
    std::process::exit(command::main());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Remote Connect runs on Windows only.");
    std::process::exit(1);
}

#[cfg(windows)]
mod command {
    use std::{
        io::{self, Write},
        path::{Path, PathBuf},
        time::{Duration, Instant},
    };

    use remote_connect_cli::{instance, path, pipe};
    use serde_json::{Value, json};

    const HELP: &str = "\
Usage: remote-connect <command> [--json]

  status        Show whether people can connect and who is connected
  open          Open the Remote Connect window
  start         Let people connect, like Start in the window
  stop          Disconnect everyone and take no connections until start
  pair <code>   Pair with the dashboard that made the code in Add device
  unpair        Remove this computer from its dashboard
  disconnect    Disconnect from the dashboard until start
  block         Block all connections, also after a restart, until unblock
  unblock       Allow connections again after block
  update        Check for a new version
  version       Show the version
  help          Show this help

pair, unpair and unblock ask you to confirm in the Remote Connect window.
--json prints one JSON object. The exit code is 0 when it worked and 1 when it didn't.";

    const VERSION: &str = env!("REMOTE_VERSION");
    const CLOSED: &str = "Remote Connect isn't running. Run remote-connect open, then try again.";
    /// How long a copy that just started may take to answer.
    const STARTING: Duration = Duration::from_secs(30);

    /// What to print: text for people, and the fields `--json` adds.
    #[derive(Debug)]
    struct Done {
        text: String,
        fields: Value,
    }

    fn done(text: impl Into<String>, fields: Value) -> Result<Done, String> {
        Ok(Done { text: text.into(), fields })
    }

    #[derive(Debug, PartialEq)]
    enum Command {
        Help,
        Version,
        Open,
        /// The installer's and uninstaller's change to PATH. Not in the help.
        Path(path::Change),
        /// One the app does: its name, and pair's code.
        Ask(&'static str, Option<String>),
    }

    /// Reads the arguments. Errors never repeat one: it could be a pairing code.
    fn parse(words: &[String]) -> Result<Command, String> {
        const ASKED: [&str; 8] = ["status", "start", "stop", "unpair", "disconnect", "block", "unblock", "update"];
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        Ok(match words[..] {
            [] | ["help" | "--help" | "-h", ..] => Command::Help,
            ["version" | "--version"] => Command::Version,
            ["open"] => Command::Open,
            ["--setup-path", "add"] => Command::Path(path::Change::Add),
            ["--setup-path", "remove"] => Command::Path(path::Change::Remove),
            ["pair", code] if !code.starts_with('-') => Command::Ask("pair", Some(code.to_owned())),
            ["pair", ..] => return Err("Give the pairing code from Add device in your dashboard: remote-connect pair <code>".into()),
            [name @ ("open" | "version"), ..] => return Err(format!("{name} takes nothing after it. Run remote-connect help.")),
            [name, ref rest @ ..] => match ASKED.iter().find(|n| **n == name) {
                Some(name) if rest.is_empty() => Command::Ask(name, None),
                Some(name) => return Err(format!("{name} takes nothing after it. Run remote-connect help.")),
                None => return Err("Unknown command. Run remote-connect help.".into()),
            },
        })
    }

    pub fn main() -> i32 {
        let mut words: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
        let before = words.len();
        words.retain(|w| w != "--json");
        let json = words.len() != before;
        let result = parse(&words).and_then(|command| run(command, json));
        let ok = result.is_ok();
        if json {
            print(&mut io::stdout(), &object(result).to_string());
        } else {
            match result {
                Ok(done) => print(&mut io::stdout(), &done.text),
                Err(error) => print(&mut io::stderr(), &error),
            }
        }
        i32::from(!ok)
    }

    fn object(result: Result<Done, String>) -> Value {
        match result {
            Ok(done) => {
                let mut all = json!({ "ok": true });
                if let (Some(all), Value::Object(fields)) = (all.as_object_mut(), done.fields) {
                    all.extend(fields);
                }
                all
            }
            Err(error) => json!({ "ok": false, "error": error }),
        }
    }

    /// One text. A name in it comes from the dashboard, so nothing in it may steer the terminal.
    fn print(to: &mut dyn Write, text: &str) {
        let plain: String = text.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
        let _ = writeln!(to, "{plain}");
    }

    fn run(command: Command, json: bool) -> Result<Done, String> {
        match command {
            Command::Help => done(HELP, json!({ "help": HELP })),
            Command::Version => done(format!("Remote Connect {VERSION}"), json!({ "version": VERSION })),
            Command::Open => {
                launch(&app()?, false)?;
                done("Opened Remote Connect.", json!({}))
            }
            Command::Path(change) => {
                let bin = here()?;
                let changed = path::apply(&bin, change).map_err(|e| format!("Couldn't change PATH: {e}"))?;
                done(if changed { "PATH changed." } else { "PATH was right already." }, json!({ "changed": changed }))
            }
            Command::Ask(name, code) => ask(name, code, json),
        }
    }

    /// This command's folder, `bin` in the install folder.
    fn here() -> Result<PathBuf, String> {
        std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).ok_or_else(|| "Couldn't find the install folder.".into())
    }

    fn app() -> Result<PathBuf, String> {
        here()?.parent().map(|dir| dir.join("Remote.exe")).filter(|app| app.is_file())
            .ok_or_else(|| "Remote Connect isn't installed beside this command. Install it again.".into())
    }

    /// How long the app may take to answer. It waits for the person or the network a little less long itself.
    fn patience(name: &str) -> Duration {
        Duration::from_secs(match name {
            "pair" | "unpair" | "unblock" => 200,
            "update" => 180,
            _ => 45,
        })
    }

    fn ask(name: &str, code: Option<String>, json: bool) -> Result<Done, String> {
        let (instance, app) = (instance(), app()?);
        if !pipe::running(&instance) {
            if elsewhere(&app) {
                return Err("Remote Connect runs on this computer's desktop, which this terminal can't reach. Run this from a terminal there.".into());
            }
            match name {
                "status" => return done("Remote Connect isn't running. Run remote-connect open to open it.", json!({ "running": false, "version": VERSION })),
                "start" => launch(&app, true)?,
                _ => return Err(CLOSED.into()),
            }
        }
        let pipe = pipe::connect(&instance, &app, STARTING).map_err(|e| match e.kind() {
            io::ErrorKind::PermissionDenied => "Another program answered instead of Remote Connect, so nothing was sent.",
            _ => "Remote Connect didn't answer. Close it from the notification area, then open it again.",
        })?;
        let mut request = json!({ "command": name });
        if let Some(code) = code {
            request["code"] = code.into();
        }
        const GONE: &str = "Remote Connect closed before it answered.";
        pipe.write(&request.to_string()).map_err(|_| GONE)?;
        let until = Instant::now() + patience(name);
        loop {
            let answer = pipe.read(pipe::MAX_ANSWER, until.saturating_duration_since(Instant::now())).map_err(|e| match e.kind() {
                io::ErrorKind::TimedOut => "Remote Connect took too long to answer.",
                _ => GONE,
            })?;
            let mut answer: Value = serde_json::from_str(&answer).map_err(|_| "Remote Connect gave an answer this command can't read.")?;
            if let Some(waiting) = answer["waiting"].as_str() {
                // Standard output stays one JSON object.
                if json { print(&mut io::stderr(), waiting) } else { print(&mut io::stdout(), waiting) }
                continue;
            }
            if answer["ok"] != true {
                return Err(answer["error"].as_str().unwrap_or("It didn't work.").to_owned());
            }
            let text = answer["text"].as_str().unwrap_or("Done.").to_owned();
            if let Some(fields) = answer.as_object_mut() {
                fields.remove("text");
            }
            return done(text, answer);
        }
    }

    /// Whether this install's app runs in another Windows session, as it does for a command run over SSH.
    fn elsewhere(app: &Path) -> bool {
        use std::{mem::zeroed, os::windows::ffi::OsStringExt};
        use windows_sys::Win32::{
            Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
            System::{
                Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
                RemoteDesktop::ProcessIdToSessionId,
                Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
            },
        };
        let session = |pid| {
            let mut id = 0;
            // SAFETY: the out pointer is valid.
            (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
        };
        let here = session(std::process::id());
        // SAFETY: every handle is checked and closed once, and each buffer is passed with its own size.
        unsafe {
            let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if all == INVALID_HANDLE_VALUE {
                return false;
            }
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..zeroed() };
            let mut found = false;
            let mut more = Process32FirstW(all, &mut entry) != 0;
            while more && !found {
                let pid = entry.th32ProcessID;
                if session(pid) != here {
                    let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                    if !process.is_null() {
                        let (mut path, mut len) = ([0u16; 1024], 1024);
                        if QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len) != 0 {
                            found = std::ffi::OsString::from_wide(&path[..len as usize]).eq_ignore_ascii_case(app);
                        }
                        CloseHandle(process);
                    }
                }
                more = Process32NextW(all, &mut entry) != 0;
            }
            CloseHandle(all);
            found
        }
    }

    /// Starts Remote Connect, which shows the running copy's window if there is one (src/tray.rs claim_instance).
    fn launch(app: &Path, minimized: bool) -> Result<(), String> {
        use std::{mem::zeroed, os::windows::ffi::OsStrExt, ptr::null};
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            System::{
                RemoteDesktop::ProcessIdToSessionId,
                Threading::{CREATE_NEW_PROCESS_GROUP, CreateProcessW, DETACHED_PROCESS, PROCESS_INFORMATION, STARTUPINFOW},
            },
        };
        let mut session = 0;
        // SAFETY: the out pointer is valid.
        if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } != 0 && session == 0 {
            return Err("Remote Connect opens only for someone signed in to Windows on this computer. Run this from a terminal on its desktop.".into());
        }
        if raised() && !pipe::running(&instance()) {
            return Err("This terminal runs as administrator, and Remote Connect shouldn't. Use a normal terminal or the Start menu.".into());
        }
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain([0]).collect::<Vec<u16>>();
        let mut line = std::ffi::OsString::from("\"");
        line.push(app);
        line.push(if minimized { "\" --minimized" } else { "\"" });
        let (file, mut line, dir) = (wide(app.as_os_str()), wide(&line), app.parent().map(|d| wide(d.as_os_str())).unwrap_or_else(|| vec![0]));
        // SAFETY: every text ends with a null and outlives the call, and both handles it gives are closed once. The app
        // inherits no handle, so whoever reads this command's output isn't kept waiting for the app to end.
        unsafe {
            let startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..zeroed() };
            let mut process: PROCESS_INFORMATION = zeroed();
            if CreateProcessW(file.as_ptr(), line.as_mut_ptr(), null(), null(), 0, DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP, null(), dir.as_ptr(), &startup, &mut process) == 0 {
                return Err(format!("Couldn't open Remote Connect: {}", io::Error::last_os_error()));
            }
            CloseHandle(process.hThread);
            CloseHandle(process.hProcess);
        }
        if minimized {
            // It holds its name before anything slow, so a command that finds no name knows it isn't running.
            let until = Instant::now() + STARTING;
            while !pipe::running(&instance()) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Ok(())
    }

    /// Whether this terminal was raised by a UAC prompt. An account that always has administrator rights isn't.
    fn raised() -> bool {
        use std::ptr::null_mut;
        use windows_sys::Win32::{
            Foundation::CloseHandle,
            Security::{GetTokenInformation, TOKEN_QUERY, TokenElevationType, TokenElevationTypeFull},
            System::Threading::{GetCurrentProcess, OpenProcessToken},
        };
        let (mut token, mut kind, mut size) = (null_mut(), 0i32, 0);
        // SAFETY: the token is checked and closed once, and the out buffer's size is passed.
        unsafe {
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return false;
            }
            let read = GetTokenInformation(token, TokenElevationType, (&raw mut kind).cast(), size_of_val(&kind) as u32, &mut size) != 0;
            CloseHandle(token);
            read && kind == TokenElevationTypeFull
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn read(line: &str) -> Result<Command, String> {
            parse(&line.split_whitespace().map(String::from).collect::<Vec<_>>())
        }

        #[test]
        fn reads_every_command_in_the_help() {
            let listed: Vec<&str> = HELP.lines().filter_map(|l| l.strip_prefix("  ")).filter_map(|l| l.split_whitespace().next()).collect();
            assert_eq!(listed, ["status", "open", "start", "stop", "pair", "unpair", "disconnect", "block", "unblock", "update", "version", "help"]);
            for name in listed.into_iter().filter(|n| *n != "pair") {
                assert!(read(name).is_ok(), "{name}");
            }
            assert_eq!(read("pair RMT1-abc"), Ok(Command::Ask("pair", Some("RMT1-abc".into()))));
            assert_eq!(read(""), Ok(Command::Help));
            assert_eq!(read("--setup-path remove"), Ok(Command::Path(path::Change::Remove)));
        }

        #[test]
        fn errors_never_repeat_an_argument() {
            for line in ["RMT1-secret", "pair", "pair --RMT1-secret", "pair RMT1-secret RMT1-secret", "status RMT1-secret", "--setup-path RMT1-secret", "stop --RMT1-secret"] {
                let error = read(line).unwrap_err();
                assert!(!error.contains("secret") && error.contains("remote-connect"), "{error}");
            }
        }

        #[test]
        fn answers_are_one_object_and_plain_text() {
            assert_eq!(object(done("text", json!({ "running": false }))), json!({ "ok": true, "running": false }));
            assert_eq!(object(Err("No.".into())), json!({ "ok": false, "error": "No." }));
            let mut out = Vec::new();
            print(&mut out, "Ada\u{1b}[2J is viewing\r\nLine");
            assert_eq!(out, b"Ada[2J is viewing\nLine\n");
        }
    }
}
