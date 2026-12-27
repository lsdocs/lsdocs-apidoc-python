//! What a Python runtime says of native extension modules: one that runs
//! [`SCRIPT`], in a process of its own.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use lsdocs_apidoc_plugin::Run;
use serde::Deserialize;
use serde_json::{Value, json};

/// Describes modules as the text of stubs. It gets one request per line and
/// answers it with one.
const SCRIPT: &str = include_str!("inspect_native.py");

/// Reads [`SCRIPT`], a JSON string on the first line, and runs it. Not a
/// byte after that line is read.
const START: &str = "import json; exec(compile(json.loads(open(0, 'rb', 0, closefd=False)\
                     .readline()), '<lsdocs>', 'exec'))";

/// How long a module may take to load.
const LIMIT: Duration = Duration::from_secs(60);

/// Which Python there is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Python {
    /// The one the `python` setting names.
    Named(PathBuf),
    /// That of the environment this program is installed in.
    Own(PathBuf),
    /// None is known.
    Unknown,
    /// None is wanted.
    Off,
}

impl Python {
    /// The one `options` name, for the project at `root`, or else that of
    /// the environment this program is in.
    pub fn of(options: &Value, root: &Path) -> Result<Self, String> {
        let Some(value) = options.get("python") else {
            let own = std::env::current_exe().ok();
            return Ok(own
                .and_then(|exe| of_environment(&exe))
                .map_or(Self::Unknown, Self::Own));
        };
        let Some(named) = value.as_str() else {
            return Err(
                "`python` must be a command, or the path of an interpreter or an environment"
                    .into(),
            );
        };
        if named.is_empty() {
            return Ok(Self::Off);
        }
        let path = root.join(named);
        if let Some(python) = interpreter_in(&path) {
            return Ok(Self::Named(python));
        }
        if path.is_file() {
            return Ok(Self::Named(path));
        }
        // A project may well have a directory `python`.
        match named.contains(['/', '\\']) {
            true if path.is_dir() => Err(format!(
                "`python`: there is no interpreter in the environment `{named}`"
            )),
            true => Err(format!("`python`: there is no `{named}`")),
            false => Ok(Self::Named(named.into())),
        }
    }

    /// What identifies the one there is unless the settings name another.
    pub fn key() -> String {
        match Self::of(&json!({}), Path::new("")) {
            Ok(Self::Own(path)) => path.to_string_lossy().into_owned(),
            _ => String::new(),
        }
    }
}

/// The interpreter of the environment in the directory `dir`.
fn interpreter_in(dir: &Path) -> Option<PathBuf> {
    [
        "Scripts/python.exe",
        "python.exe",
        "bin/python3",
        "bin/python",
    ]
    .iter()
    .map(|file| dir.join(file))
    .find(|file| file.is_file())
}

/// The interpreter of the environment the program `exe` was installed in by
/// pip. Not one that is only beside it.
pub(crate) fn of_environment(exe: &Path) -> Option<PathBuf> {
    let exe = exe.canonicalize().ok()?;
    // Windows' `\\?\C:\...` is of no use to others.
    let exe = match exe.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(text) if !text.starts_with("UNC") => PathBuf::from(text),
        _ => exe,
    };
    let dir = exe.parent()?.parent()?;
    let python = interpreter_in(dir)?;
    let mut libraries = vec![dir.join("Lib/site-packages")];
    for lib in std::fs::read_dir(dir.join("lib"))
        .into_iter()
        .flatten()
        .flatten()
    {
        libraries.push(lib.path().join("site-packages"));
        libraries.push(lib.path().join("dist-packages"));
    }
    // The packages whose wheels have this plugin.
    let is_ours = |name: &str| {
        name.ends_with(".dist-info")
            && ["lsdocs-", "lsdocs_apidoc_python-"]
                .iter()
                .any(|p| name.starts_with(p))
    };
    libraries
        .iter()
        .flat_map(|dir| std::fs::read_dir(dir).into_iter().flatten().flatten())
        .any(|entry| is_ours(&entry.file_name().to_string_lossy()))
        .then_some(python)
}

/// A module as the runtime describes it: it, and those in it.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Described {
    pub modules: Vec<Stub>,
    /// Its file.
    pub file: Option<String>,
}

/// The stub of a module.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Stub {
    pub name: String,
    pub stub: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Answer {
    Described(Described),
    Failed { error: String },
}

/// The processes that load modules, by the directories they import from
/// besides those of the environment.
pub(crate) struct Runtime {
    python: PathBuf,
    root: PathBuf,
    workers: HashMap<Vec<PathBuf>, Worker>,
    limit: Duration,
}

impl Runtime {
    pub fn new(python: PathBuf, root: &Path) -> Self {
        Self {
            python,
            root: root.to_owned(),
            workers: HashMap::new(),
            limit: LIMIT,
        }
    }

    #[cfg(test)]
    pub fn with_limit(self, limit: Duration) -> Self {
        Self { limit, ..self }
    }

    /// Describes `module`, imported from `dirs` before all others, or says
    /// why it cannot.
    pub fn describe(
        &mut self,
        module: &str,
        dirs: &[PathBuf],
        run: &Run,
    ) -> Result<Described, String> {
        let mut worker = match self.workers.remove(dirs) {
            Some(worker) => worker,
            None => Worker::start(&self.python, dirs, &self.root)
                .map_err(|e| format!("cannot run `{}`: {e}", self.python.display()))?,
        };
        // One that fails is gone: the next module gets another.
        let answer = worker.ask(module, self.limit, run)?;
        self.workers.insert(dirs.to_vec(), worker);
        match serde_json::from_str(&answer) {
            Ok(Answer::Described(described)) => Ok(described),
            Ok(Answer::Failed { error }) => Err(error),
            Err(e) => Err(format!("its description cannot be read: {e}")),
        }
    }
}

/// A process that runs [`SCRIPT`].
struct Worker {
    child: Child,
    /// Closed to end it.
    requests: Option<ChildStdin>,
    answers: Receiver<String>,
    /// The last line it wrote to stderr, of errors.
    said: Arc<Mutex<String>>,
    listener: std::thread::JoinHandle<()>,
    has_answered: bool,
}

impl Worker {
    fn start(python: &Path, dirs: &[PathBuf], root: &Path) -> std::io::Result<Self> {
        let mut command = Command::new(python);
        command
            // No import from the working directory (3.11).
            .args(["-P", "-c", START])
            .args(dirs)
            .current_dir(root)
            // Loading a package leaves nothing in the project.
            .env("PYTHONDONTWRITEBYTECODE", "1")
            // A set shows its items in the same order each time.
            .env("PYTHONHASHSEED", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let missing = || std::io::Error::other("no pipe");
        let requests = child.stdin.take().ok_or_else(missing)?;
        let stdout = child.stdout.take().ok_or_else(missing)?;
        let stderr = child.stderr.take().ok_or_else(missing)?;
        let (sender, answers) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let said = Arc::new(Mutex::new(String::new()));
        let last = Arc::clone(&said);
        let listener = std::thread::spawn(move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line).trim().to_owned();
                if let Ok(mut last) = last.lock()
                    && !line.is_empty()
                {
                    *last = line;
                }
            }
        });
        let mut worker = Self {
            child,
            requests: Some(requests),
            answers,
            said,
            listener,
            has_answered: false,
        };
        // If it is gone already, its first answer says so.
        let _ = worker.write(&json!(SCRIPT));
        Ok(worker)
    }

    fn write(&mut self, value: &Value) -> std::io::Result<()> {
        let Some(requests) = &mut self.requests else {
            return Ok(());
        };
        writeln!(requests, "{value}")?;
        requests.flush()
    }

    /// The answer for `module`, within `limit`.
    fn ask(&mut self, module: &str, limit: Duration, run: &Run) -> Result<String, String> {
        let _ = self.write(&json!({ "module": module }));
        let start = Instant::now();
        loop {
            match self.answers.recv_timeout(Duration::from_millis(50)) {
                Ok(answer) => {
                    self.has_answered = true;
                    return Ok(answer);
                }
                Err(RecvTimeoutError::Timeout) if run.cancelled() => return Err("cancelled".into()),
                Err(RecvTimeoutError::Timeout) if start.elapsed() < limit => {}
                Err(RecvTimeoutError::Timeout) => {
                    return Err(format!("it took over {} seconds to load", limit.as_secs()));
                }
                Err(RecvTimeoutError::Disconnected) => return Err(self.ended()),
            }
        }
    }

    /// Why the process ended.
    fn ended(&mut self) -> String {
        // It may have closed its pipes and go on.
        for _ in 0..100 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let status = self.child.wait().map(|s| s.to_string()).unwrap_or_default();
        // Its last words may still be on their way; not for long, as what it
        // started may go on with its stderr.
        for _ in 0..20 {
            if self.listener.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let said = self.said.lock().map(|s| s.clone()).unwrap_or_default();
        let mut out = format!("Python ended ({status})");
        if !said.is_empty() {
            out.push_str(&format!(": {said}"));
        }
        if !self.has_answered && said.contains("python -h") {
            out.push_str(" (Python 3.11 or later is needed)");
        }
        out
    }
}

impl Drop for Worker {
    /// It ends on its own once there are no more requests, unless it hangs.
    /// The interpreter of an environment on Windows starts another one, which
    /// goes on for a while if only the first is killed.
    fn drop(&mut self) {
        self.requests = None;
        for _ in 0..50 {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
