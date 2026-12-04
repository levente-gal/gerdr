//! gerdr's ACP host: the gerdr binary run by an ACP agent's command name
//! (`cursor-acp`) in a herdr pane (docs/adr/0002). It runs the agent's ACP
//! server and holds its one session; writes what happens to the chat's
//! log (`acp`); tells gerdr live, asks included (`chat::live`); tells herdr
//! the agent's state and how to resume it; and takes what is typed into
//! the pane as prompts, drawing a plain view of the chat above a status
//! row and an input row.
//!
//! What it takes: `[--resume <id>] [--model <model>] [--id-file <file>]
//! [--trust] [--add-dir <dir>]… [--] [prompt…]`. `--id-file` gets a new
//! session's id, for gerdr to go back to it (`Integration::new_chat`). `--trust` and `--add-dir` are taken
//! for the TUI's command lines and do nothing: ACP has no such thing.
//!
//! In the pane: Enter sends, a paste keeps its lines, Shift+Tab steps the
//! mode, Esc stops the turn, `/model <id or name>` switches the model, a
//! digit answers an ask (an option; a question's option, 0 skips them; 1
//! builds a plan, 2 keeps planning), Ctrl+C twice or Ctrl+D quits.
//!
//! Cursor's own asks (`cursor/ask_question`, `cursor/create_plan`) go to
//! gerdr as question and plan cards. A plan approved is built once the turn
//! ends, in the agent's first mode, as Cursor's TUI does.

use std::{
    collections::{HashMap, VecDeque},
    fs::File,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use super::{STATUS, log_dir, log_path, models_path};
use crate::{
    agents::integrations::Integration,
    agents::integrations::common::build,
    ai_work::locate::Homes,
    chat::live::{
        self, Answer, Answers, AskReply, Choice, LiveEvent, Question, QuestionOption, What,
    },
};

/// The source gerdr's host reports to herdr as.
const SOURCE: &str = "gerdr-acp";
/// How often new text is written to the log, at most.
const FLUSH: Duration = Duration::from_millis(250);
/// How often the session is told to gerdr again: a gerdr started since
/// hears it.
const RETELL: Duration = Duration::from_secs(5);

/// Run the host of `agent` and end the process.
pub fn run(agent: &'static dyn Integration) -> ! {
    let code = match Args::parse(std::env::args().skip(1)) {
        Err(said) => {
            println!("{said}");
            0
        }
        Ok(args) => match Host::start(agent, args) {
            Ok(mut host) => {
                let code = host.serve();
                host.end();
                code
            }
            Err(err) => {
                eprintln!("{}: {err}", agent.label());
                1
            }
        },
    };
    std::process::exit(code);
}

/// The host's command line.
#[derive(Debug, Default, PartialEq, Eq)]
struct Args {
    resume: Option<String>,
    model: Option<String>,
    id_file: Option<PathBuf>,
    prompt: Option<String>,
}

impl Args {
    /// `Err` with what to print, for `--help` and `--version`.
    fn parse(args: impl Iterator<Item = String>) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut words = Vec::new();
        let mut args = args.peekable();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--" => words.extend(args.by_ref()),
                "--help" | "-h" => return Err(USAGE.to_owned()),
                "--version" => return Err(env!("CARGO_PKG_VERSION").to_owned()),
                "--resume" => parsed.resume = args.next(),
                "--model" => parsed.model = args.next(),
                "--id-file" => parsed.id_file = args.next().map(PathBuf::from),
                "--add-dir" => drop(args.next()),
                "--trust" | "-f" | "--force" => {}
                _ => words.push(arg),
            }
        }
        let prompt = words.join(" ");
        parsed.prompt = (!prompt.trim().is_empty()).then_some(prompt);
        // The same command run again (a restarted pane) goes back to the
        // chat it made, without its first message again.
        let kept = (parsed.id_file.as_ref()).and_then(|f| std::fs::read_to_string(f).ok());
        if parsed.resume.is_none()
            && let Some(id) = kept
                .map(|id| id.trim().to_owned())
                .filter(|id| !id.is_empty())
        {
            parsed.resume = Some(id);
            parsed.prompt = None;
            parsed.id_file = None;
        }
        Ok(parsed)
    }
}

const USAGE: &str =
    "gerdr's ACP host: [--resume <id>] [--model <model>] [--id-file <file>] [--] [prompt…]";

/// What the host waits on.
enum Msg {
    /// A message from the agent's server.
    Agent(Value),
    /// Its server ended.
    AgentGone,
    /// Bytes typed into the pane; none: its input ended.
    Keys(Vec<u8>),
    /// gerdr's answer to ask `n`: none when nobody answered there.
    Asked(u64, Option<Answer>),
}

/// What a request of the host's waits for.
enum Wait {
    Init,
    New,
    Load,
    Prompt,
    Mode(String),
    Model(String),
    /// Whether the agent approves every tool itself (`_x.ai/sessions/list`).
    Auto,
}

/// What goes to gerdr and herdr, in order, off the host's thread.
enum Job {
    Tell(What),
    Report(&'static str),
}

/// An ask of the agent's that waits for an answer.
struct Asking {
    /// The request's id, to answer it by.
    rpc: Value,
    kind: AskKind,
    /// Its id to gerdr.
    ask: String,
}

/// What an ask asks.
enum AskKind {
    /// To run a tool (`session/request_permission`): its options.
    Permission(Vec<Value>),
    /// Questions (Cursor's `cursor/ask_question`): as asked, and the
    /// answers picked in the pane so far, one a question in order.
    Questions(Vec<Value>, Vec<Value>),
    /// To go ahead with its plan (Cursor's `cursor/create_plan`).
    Plan,
}

/// How every ask is answered when nobody answers it.
fn cancelled() -> Value {
    json!({"outcome": {"outcome": "cancelled"}})
}

/// What the user is told to build an approved plan with, in the agent's
/// first mode (Cursor's Agent).
const BUILD: &str = "Build the plan.";

/// Text that streams in: an answer or thinking.
struct Streaming {
    id: String,
    /// `say` or `think`.
    kind: &'static str,
    /// What came since it was last written.
    pending: String,
}

struct Host {
    name: &'static str,
    child: Child,
    to_agent: ChildStdin,
    rx: Receiver<Msg>,
    tx: Sender<Msg>,
    jobs: Option<Sender<Job>>,
    args: Args,
    cwd: PathBuf,
    dir: PathBuf,
    next_rpc: u64,
    waits: HashMap<u64, Wait>,
    session: Option<String>,
    log: Option<File>,
    /// A resumed session's log was there: what the agent replays isn't
    /// written again.
    replaying: bool,
    busy: bool,
    queue: VecDeque<String>,
    streaming: Option<Streaming>,
    flushed: Instant,
    /// Tool calls by the agent's id: the log's id, and the call as it is.
    tools: HashMap<String, (String, Value)>,
    plan_id: Option<String>,
    n: u64,
    modes: Vec<(String, String)>,
    mode: String,
    models: Vec<(String, String)>,
    model: String,
    asks: VecDeque<(u64, Asking)>,
    /// A plan was approved: it is built once the turn ends.
    build: bool,
    /// What is sent once the mode switch asked for is done.
    after_mode: Option<String>,
    screen: Screen,
    told: Instant,
    quit_armed: bool,
    keys: Keys,
    /// The agent offers `/always-approve` (Grok's): the status row says
    /// whether it is on.
    offers_auto: bool,
    /// Whether it approves every tool itself, as last read; `None` before
    /// that, or when the read failed.
    auto: Option<bool>,
    /// Whether it was read once: before, the status row doesn't say.
    auto_read: bool,
    /// What the status row last said of the agent (`idle`, `working`, …).
    state: String,
}

impl Host {
    fn start(agent: &'static dyn Integration, args: Args) -> Result<Self, String> {
        let name = agent.command().ok_or("it has no command")?;
        let (program, server_args) = agent.acp_server().ok_or("it has no ACP server")?;
        let homes = Homes::here().ok_or("no home folder")?;
        let cwd = std::env::current_dir().map_err(|err| format!("its folder: {err}"))?;
        let mut command = Command::new(program);
        command
            .args(server_args)
            .current_dir(&cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // SAFETY: prctl only sets a flag of the child; it may run between
        // fork and exec. The server ends with the host, however it ends
        // (herdr closing the pane, a kill).
        unsafe {
            std::os::unix::process::CommandExt::pre_exec(&mut command, || {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = command
            .spawn()
            .map_err(|err| format!("couldn't run `{program}`: {err}"))?;
        let (tx, rx) = mpsc::channel();
        let to_agent = child.stdin.take().ok_or("no input to it")?;
        spawn_lines(child.stdout.take().ok_or("no output of it")?, tx.clone());
        spawn_stderr(child.stderr.take(), tx.clone());
        spawn_keys(tx.clone());
        let mut host = Self {
            name,
            child,
            to_agent,
            rx,
            tx,
            jobs: spawn_jobs(name),
            args,
            cwd,
            dir: log_dir(&homes.acp, name),
            next_rpc: 0,
            waits: HashMap::new(),
            session: None,
            log: None,
            replaying: false,
            busy: false,
            queue: VecDeque::new(),
            streaming: None,
            flushed: Instant::now(),
            tools: HashMap::new(),
            plan_id: None,
            n: 0,
            offers_auto: false,
            auto: None,
            auto_read: false,
            state: String::new(),
            modes: Vec::new(),
            mode: String::new(),
            models: Vec::new(),
            model: String::new(),
            asks: VecDeque::new(),
            build: false,
            after_mode: None,
            screen: Screen::open(),
            told: Instant::now(),
            quit_armed: false,
            keys: Keys::default(),
        };
        host.screen.status = format!("{STATUS}starting {}…", agent.label());
        host.screen.bottom();
        let init = json!({
            "protocolVersion": 1,
            "clientCapabilities": {"fs": {"readTextFile": false, "writeTextFile": false}, "terminal": false},
            "clientInfo": {"name": "gerdr", "version": env!("CARGO_PKG_VERSION")},
        });
        host.request("initialize", init, Wait::Init);
        Ok(host)
    }

    /// Serve until the user quits or the agent ends: the exit code.
    fn serve(&mut self) -> i32 {
        loop {
            match self.rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Msg::Agent(msg)) => self.on_agent(msg),
                Ok(Msg::AgentGone) | Err(RecvTimeoutError::Disconnected) => {
                    self.close_text();
                    self.say("\nThe agent's ACP server ended.");
                    return 1;
                }
                Ok(Msg::Keys(keys)) if keys.is_empty() => return 0,
                Ok(Msg::Keys(keys)) => {
                    if self.typed(&keys) {
                        return 0;
                    }
                }
                Ok(Msg::Asked(n, answer)) => self.asked(n, answer),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.tick();
        }
    }

    /// What is due each round: new text written, a resized pane drawn,
    /// the session told again.
    fn tick(&mut self) {
        if self.flushed.elapsed() >= FLUSH {
            self.flush();
        }
        self.screen.resized();
        if self.told.elapsed() >= RETELL {
            self.tell_session();
        }
    }

    fn end(&mut self) {
        self.flush();
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.screen.close();
    }

    // Talking to the agent.

    fn send(&mut self, msg: &Value) {
        let mut line = msg.to_string();
        line.push('\n');
        let _ = self.to_agent.write_all(line.as_bytes());
        let _ = self.to_agent.flush();
    }

    fn request(&mut self, method: &str, params: Value, wait: Wait) {
        self.next_rpc += 1;
        let id = self.next_rpc;
        self.waits.insert(id, wait);
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
    }

    fn reply(&mut self, id: &Value, result: Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    fn on_agent(&mut self, msg: Value) {
        let method = msg["method"].as_str().map(str::to_owned);
        match (method, msg.get("id")) {
            (Some(method), Some(id)) => self.agent_asks(&method, id.clone(), &msg["params"]),
            (Some(method), None) if method == "session/update" => {
                self.update(&msg["params"]["update"]);
            }
            (Some(method), None) if method == "gerdr/stderr" => {
                let line = msg["params"]["line"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.say(&line);
            }
            (Some(_), None) => {}
            (None, Some(id)) => {
                let wait = id.as_u64().and_then(|id| self.waits.remove(&id));
                match msg.get("error") {
                    Some(err) => self.failed(wait, err),
                    None => self.answered(wait, &msg["result"]),
                }
            }
            (None, None) => {}
        }
    }

    /// A request of ours was answered with `result`.
    fn answered(&mut self, wait: Option<Wait>, result: &Value) {
        match wait {
            Some(Wait::Init) => match self.args.resume.clone() {
                Some(id) => self.load(id),
                None => {
                    let params = json!({"cwd": self.cwd, "mcpServers": []});
                    self.request("session/new", params, Wait::New);
                }
            },
            Some(Wait::New) => {
                let Some(id) = result["sessionId"].as_str().map(str::to_owned) else {
                    self.say("The agent gave no session.");
                    return;
                };
                self.open_log(&id);
                if let Some(file) = self.args.id_file.take()
                    && let Err(err) = std::fs::write(&file, &id)
                {
                    self.say(&format!(
                        "Couldn't keep the chat's id in {}: {err}",
                        file.display()
                    ));
                }
                self.began(id, result);
                if let Some(prompt) = self.args.prompt.take() {
                    self.submit(prompt);
                }
            }
            Some(Wait::Load) => {
                // What the replay left open was written before, or not at all.
                if self.replaying {
                    self.streaming = None;
                }
                self.replaying = false;
                let id = self.args.resume.clone().unwrap_or_default();
                self.began(id, result);
                if let Some(prompt) = self.args.prompt.take() {
                    self.submit(prompt);
                }
            }
            Some(Wait::Prompt) => {
                self.turn_ended(result["stopReason"].as_str().unwrap_or("end_turn"))
            }
            Some(Wait::Mode(id)) => {
                self.mode_now(&id);
                if let Some(line) = self.after_mode.take() {
                    self.submit(line);
                }
            }
            Some(Wait::Model(id)) => self.model_now(&id),
            Some(Wait::Auto) => {
                let auto = auto_of(result, self.session.as_deref());
                // Said once as it turns unread, for gerdr's toast to point at.
                if auto.is_none() && (self.auto.is_some() || !self.auto_read) {
                    self.say("Couldn't read whether the agent approves by itself: its session list doesn't say");
                }
                (self.auto, self.auto_read) = (auto, true);
                self.status(&self.state.clone());
            }
            None => {}
        }
    }

    fn failed(&mut self, wait: Option<Wait>, err: &Value) {
        let why = err["message"].as_str().unwrap_or("it failed").to_owned();
        match wait {
            Some(Wait::Init | Wait::New | Wait::Load) => {
                self.say(&format!("The agent couldn't start a session: {why}"));
                self.status("couldn't start");
            }
            Some(Wait::Prompt) => {
                self.note(&format!("The agent failed: {why}"));
                self.turn_ended("error");
            }
            Some(Wait::Auto) => {
                (self.auto, self.auto_read) = (None, true);
                self.say(&format!(
                    "Couldn't read whether the agent approves by itself: {why}"
                ));
                self.status(&self.state.clone());
            }
            Some(Wait::Mode(_) | Wait::Model(_)) => {
                self.after_mode = None;
                self.say(&format!("Couldn't switch: {why}"));
            }
            None => {}
        }
    }

    fn load(&mut self, id: String) {
        let path = log_path(&self.dir, &id);
        self.replaying = path.is_file();
        self.open_log(&id);
        let params = json!({"sessionId": id, "cwd": self.cwd, "mcpServers": []});
        self.request("session/load", params, Wait::Load);
    }

    /// Session `id` began or came back, as `result` says it.
    fn began(&mut self, id: String, result: &Value) {
        self.session = Some(id);
        let pairs = |list: &Value, id: &str| -> Vec<(String, String)> {
            (list.as_array().into_iter().flatten())
                .filter_map(|m| Some((m[id].as_str()?.to_owned(), m["name"].as_str()?.to_owned())))
                .collect()
        };
        self.modes = pairs(&result["modes"]["availableModes"], "id");
        self.mode = result["modes"]["currentModeId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.models = pairs(&result["models"]["availableModels"], "modelId");
        self.model = result["models"]["currentModelId"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        self.keep_models();
        let model = self.model_name(&self.model).to_owned();
        self.log(json!({"model": model}));
        if let Some(want) = self.args.model.take() {
            self.switch_model(&want);
        }
        self.tell_session();
        self.report("idle");
        self.status("idle");
        self.read_auto();
    }

    /// Read whether the agent approves every tool itself, where it offers
    /// `/always-approve`: at the start and after each turn, which is how
    /// the command is sent. Grok tells no one when it changes.
    fn read_auto(&mut self) {
        if self.offers_auto {
            self.request("_x.ai/sessions/list", json!({}), Wait::Auto);
        }
    }

    /// The slash commands offered here, for gerdr's `/` menu
    /// (`acp::commands`).
    fn keep_commands(&mut self, offered: &Value) {
        let listed: Vec<(String, String)> = (offered.as_array().into_iter().flatten())
            .filter_map(|c| {
                let about = c["description"].as_str().unwrap_or_default();
                Some((c["name"].as_str()?.to_owned(), about.to_owned()))
            })
            .collect();
        let offers_auto = listed.iter().any(|(name, _)| name == AUTO_COMMAND);
        if offers_auto != std::mem::replace(&mut self.offers_auto, offers_auto) {
            self.read_auto();
            self.status(&self.state.clone());
        }
        let mut kept = super::kept_commands(&self.dir);
        let cwd = self.cwd.to_string_lossy().into_owned();
        if kept.get(&cwd) == Some(&listed) {
            return;
        }
        kept.insert(cwd, listed);
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(text) = serde_json::to_string(&kept) {
            let _ = std::fs::write(super::commands_path(&self.dir), text);
        }
    }

    /// The models offered, for gerdr's pickers (`acp::models`).
    fn keep_models(&self) {
        if self.models.is_empty() {
            return;
        }
        let _ = std::fs::create_dir_all(&self.dir);
        if let Ok(text) = serde_json::to_string(&self.models) {
            let _ = std::fs::write(models_path(&self.dir), text);
        }
    }

    fn update(&mut self, update: &Value) {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        match kind {
            "agent_message_chunk" | "agent_thought_chunk" => {
                let text = update["content"]["text"].as_str().unwrap_or_default();
                let kind = if kind == "agent_message_chunk" {
                    "say"
                } else {
                    "think"
                };
                self.stream(kind, text);
            }
            "user_message_chunk" if !self.replaying => {
                self.close_text();
                let text = update["content"]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let id = self.next_id("u");
                self.log(json!({"id": id, "user": text}));
            }
            "tool_call" | "tool_call_update" => self.tool(update),
            "plan" => {
                self.close_text();
                let id = match &self.plan_id {
                    Some(id) => id.clone(),
                    None => {
                        let id = self.next_id("p");
                        self.plan_id = Some(id.clone());
                        id
                    }
                };
                self.log(json!({"id": id, "plan": update["entries"]}));
            }
            "available_commands_update" => self.keep_commands(&update["availableCommands"]),
            "session_info_update" => {
                // The pane's title: herdr and gerdr name the chat by it.
                if let Some(title) = update["title"].as_str() {
                    let title: String = title.chars().filter(|c| !c.is_control()).collect();
                    self.screen.write(&format!("\x1b]2;{title}\x07"));
                }
            }
            "current_mode_update" => {
                let id = update["currentModeId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                self.mode_now(&id);
            }
            _ => {}
        }
    }

    /// More `text` of kind `kind` (`say`, `think`).
    fn stream(&mut self, kind: &'static str, text: &str) {
        if self.streaming.as_ref().is_some_and(|s| s.kind != kind) {
            self.close_text();
        }
        if self.streaming.is_none() {
            let id = self.next_id(if kind == "say" { "a" } else { "r" });
            self.streaming = Some(Streaming {
                id,
                kind,
                pending: String::new(),
            });
            self.status(if kind == "say" {
                "answering"
            } else {
                "thinking"
            });
        }
        if let Some(s) = &mut self.streaming {
            s.pending.push_str(text);
        }
        if kind == "say" && !self.replaying {
            self.screen.print(text);
        }
    }

    /// The text streaming in written, kept open.
    fn flush(&mut self) {
        self.flushed = Instant::now();
        let Some(s) = &mut self.streaming else { return };
        if s.pending.is_empty() {
            return;
        }
        let line = json!({"id": s.id, s.kind: std::mem::take(&mut s.pending)});
        self.log(line);
    }

    /// The text streaming in ended: something else came.
    fn close_text(&mut self) {
        self.flush();
        if self.streaming.take().is_some_and(|s| s.kind == "say") {
            self.screen.end_line();
        }
    }

    fn tool(&mut self, update: &Value) {
        self.close_text();
        let Some(call) = update["toolCallId"].as_str().map(str::to_owned) else {
            return;
        };
        let fresh = !self.tools.contains_key(&call);
        if fresh {
            let id = self.next_id("t");
            self.tools.insert(call.clone(), (id, json!({})));
        }
        let (id, tool) = self.tools.get_mut(&call).expect("just put");
        let before = tool.clone();
        let was = tool["status"].as_str().unwrap_or_default().to_owned();
        for (from, to) in [("title", "title"), ("kind", "kind"), ("status", "status")] {
            if let Some(v) = update.get(from).filter(|v| !v.is_null()) {
                tool[to] = v.clone();
            }
        }
        if let Some(input) = update
            .get("rawInput")
            .filter(|v| v.as_object().is_some_and(|o| !o.is_empty()))
        {
            tool["input"] = input.clone();
        }
        if let Some(out) = out_text(update) {
            tool["out"] = Value::String(out);
        }
        let diffs: Vec<Value> = (update["content"].as_array().into_iter().flatten())
            .filter(|c| c["type"] == "diff")
            .map(|c| json!({"path": c["path"], "old": c["oldText"], "new": c["newText"]}))
            .collect();
        if !diffs.is_empty() {
            tool["diff"] = Value::Array(diffs);
        }
        let (id, tool) = (id.clone(), tool.clone());
        // Only what changed: the parser keeps the rest (`acp`'s table).
        let changed: serde_json::Map<String, Value> = (tool.as_object().into_iter().flatten())
            .filter(|(k, v)| before.get(k.as_str()) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let status = tool["status"].as_str().unwrap_or_default();
        let title = tool["title"].as_str().unwrap_or("a tool").to_owned();
        if fresh && !self.replaying {
            self.screen.print(&format!("\x1b[2m● {title}\x1b[0m\n"));
            let input = &tool["input"];
            self.job(Job::Tell(What::ToolStart {
                call: id.clone(),
                name: tool_name(&tool),
                gist: crate::agents::integrations::common::build::arg_gist(input),
            }));
        }
        let ended = matches!(status, "completed" | "failed");
        if ended && was != status && !self.replaying {
            if status == "failed" {
                self.screen.print("\x1b[2m  failed\x1b[0m\n");
            }
            self.job(Job::Tell(What::ToolEnd {
                call: id.clone(),
                failed: status == "failed",
            }));
        }
        if !changed.is_empty() {
            self.log(json!({"id": id, "tool": changed}));
        }
    }

    /// The agent asks something of the host.
    fn agent_asks(&mut self, method: &str, rpc: Value, params: &Value) {
        match method {
            "session/request_permission" => self.ask_permission(rpc, params),
            "cursor/ask_question" => self.ask_questions(rpc, params),
            "cursor/create_plan" => self.ask_plan(rpc, params),
            _ => {
                // Said on the pane: what the agent wanted and didn't get.
                self.say(&format!("({method}: not done by gerdr's host)"));
                let err = json!({"code": -32601, "message": format!("gerdr's ACP host doesn't do {method}")});
                self.send(&json!({"jsonrpc": "2.0", "id": rpc, "error": err}));
            }
        }
    }

    fn ask_permission(&mut self, rpc: Value, params: &Value) {
        self.close_text();
        let call = &params["toolCall"];
        let known = (call["toolCallId"].as_str())
            .and_then(|c| self.tools.get(c))
            .map(|(_, t)| t.clone());
        let tool = known.unwrap_or_else(|| call.clone());
        let title = (call["title"].as_str())
            .or(tool["title"].as_str())
            .unwrap_or("a tool")
            .to_owned();
        let options: Vec<Value> = params["options"].as_array().cloned().unwrap_or_default();
        let choices: Vec<String> = (options.iter().enumerate())
            .map(|(i, o)| format!("{} {}", i + 1, o["name"].as_str().unwrap_or("?")))
            .collect();
        self.screen.print(&format!(
            "\x1b[1mAllow {title}?\x1b[0m  {}\n",
            choices.join("  ")
        ));
        let input = (call.get("rawInput").or(tool.get("input")))
            .cloned()
            .unwrap_or(Value::Null);
        let (tool, input) = (tool_name(&tool), build::input_text(&input));
        let choices = options.iter().map(choice).collect();
        self.ask(rpc, AskKind::Permission(options), |ask| What::Ask {
            ask,
            tool,
            gist: title,
            input,
            questions: Vec::new(),
            choices,
            plan: false,
            tui_prompts: true,
        });
    }

    fn ask_questions(&mut self, rpc: Value, params: &Value) {
        self.close_text();
        let asked: Vec<Value> = params["questions"].as_array().cloned().unwrap_or_default();
        let questions = asked.iter().map(question).collect();
        let title = params["title"].as_str().unwrap_or("Questions").to_owned();
        self.screen.print(&format!("\x1b[1m{title}\x1b[0m\n"));
        self.print_question(&asked, 0);
        self.ask(rpc, AskKind::Questions(asked, Vec::new()), |ask| {
            What::Ask {
                ask,
                tool: "AskQuestion".into(),
                gist: title,
                input: String::new(),
                questions,
                choices: Vec::new(),
                plan: false,
                tui_prompts: true,
            }
        });
    }

    fn ask_plan(&mut self, rpc: Value, params: &Value) {
        self.close_text();
        let name = params["name"].as_str().unwrap_or("Plan").to_owned();
        let plan = match params["plan"].as_str().filter(|p| !p.trim().is_empty()) {
            Some(plan) => plan.to_owned(),
            None => params["overview"].as_str().unwrap_or_default().to_owned(),
        };
        self.screen.print(&format!(
            "\x1b[1mBuild the plan \"{name}\"?\x1b[0m  1 Build  2 Keep planning\n"
        ));
        self.ask(rpc, AskKind::Plan, |ask| What::Ask {
            ask,
            tool: "CreatePlan".into(),
            gist: name,
            input: plan,
            questions: Vec::new(),
            choices: Vec::new(),
            plan: true,
            tui_prompts: true,
        });
    }

    /// Hold ask `kind` (request `rpc`) and tell gerdr `what` of it, made
    /// with its id; its answer comes back as `Msg::Asked`.
    fn ask(&mut self, rpc: Value, kind: AskKind, what: impl FnOnce(String) -> What) {
        self.n += 1;
        let n = self.n;
        let ask = format!("acp-{}-{n}", std::process::id());
        let what = what(ask.clone());
        self.asks.push_back((n, Asking { rpc, kind, ask }));
        self.report("blocked");
        self.status("asks");
        if let Some((socket, pane)) = live::from_env() {
            let (tx, agent) = (self.tx.clone(), self.name.to_owned());
            std::thread::spawn(move || {
                let event = LiveEvent {
                    pane,
                    agent,
                    at_ms: now_ms(),
                    what,
                };
                let _ = tx.send(Msg::Asked(n, live::send(&socket, &event)));
            });
        }
    }

    /// Question `i` of `asked` on the pane, its options numbered.
    fn print_question(&mut self, asked: &[Value], i: usize) {
        let Some(q) = asked.get(i) else { return };
        let options: Vec<String> = (q["options"].as_array().into_iter().flatten().enumerate())
            .map(|(i, o)| format!("{} {}", i + 1, o["label"].as_str().unwrap_or("?")))
            .collect();
        self.screen.print(&format!(
            "  {}  {}  0 Skip\n",
            q["prompt"].as_str().unwrap_or("?"),
            options.join("  ")
        ));
    }

    /// gerdr answered ask `n`, or nobody did: then a key answers it.
    fn asked(&mut self, n: u64, answer: Option<Answer>) {
        let Some(answer) = answer.filter(|a| a.reply != AskReply::Pass) else {
            return;
        };
        let Some(at) = self.asks.iter().position(|(m, _)| *m == n) else {
            return;
        };
        let allowed = answer.reply == AskReply::Allow;
        let (result, said) = match &self.asks[at].1.kind {
            AskKind::Permission(options) => permission_outcome(picked(options, answer.reply)),
            AskKind::Questions(asked, _) => match (allowed, &answer.answers) {
                (true, Some(answers)) => answered(asked, answers),
                _ => skipped("The user skipped the questions."),
            },
            AskKind::Plan if allowed => (accepted(), "Build".to_owned()),
            AskKind::Plan => {
                let why = (answer.message.clone())
                    .unwrap_or_else(|| "The user sent the plan back.".into());
                (
                    json!({"outcome": {"outcome": "rejected", "reason": why}}),
                    "Sent back".into(),
                )
            }
        };
        if matches!(self.asks[at].1.kind, AskKind::Plan) && allowed {
            self.build = true;
        }
        self.settle(at, result, &said, false);
    }

    /// A key typed in the pane while the first ask waits: a digit answers it.
    /// Whether it took the key.
    fn key_asked(&mut self, digit: usize) -> bool {
        let Some((_, asking)) = self.asks.front_mut() else {
            return false;
        };
        let (result, said) = match &mut asking.kind {
            AskKind::Permission(options) => {
                permission_outcome(digit.checked_sub(1).and_then(|i| options.get(i)))
            }
            AskKind::Plan => match digit {
                1 => {
                    self.build = true;
                    (accepted(), "Build".to_owned())
                }
                2 => (
                    json!({"outcome": {"outcome": "rejected", "reason": "The user wants to keep planning."}}),
                    "Keep planning".into(),
                ),
                _ => return false,
            },
            AskKind::Questions(asked, picked) => {
                let i = picked.len();
                let q = asked.get(i).cloned().unwrap_or_default();
                let option = (digit.checked_sub(1))
                    .and_then(|d| q["options"].as_array()?.get(d))
                    .and_then(|o| o["id"].as_str());
                match option {
                    _ if digit == 0 => skipped("The user skipped the questions."),
                    None => return false,
                    Some(id) => {
                        picked.push(json!({"questionId": q["id"], "selectedOptionIds": [id]}));
                        if picked.len() < asked.len() {
                            let asked = asked.clone();
                            self.print_question(&asked, i + 1);
                            return true;
                        }
                        let answers = std::mem::take(picked);
                        (
                            json!({"outcome": {"outcome": "answered", "answers": answers}}),
                            "Answered".into(),
                        )
                    }
                }
            }
        };
        self.settle(0, result, &said, true);
        true
    }

    /// Settle the ask at `at` with `result`, the user told `said`; `here`
    /// when it was answered in the pane, not in gerdr.
    fn settle(&mut self, at: usize, result: Value, said: &str, here: bool) {
        let Some((_, asking)) = self.asks.remove(at) else {
            return;
        };
        self.reply(&asking.rpc, result);
        self.screen.print(&format!("\x1b[2m  → {said}\x1b[0m\n"));
        if here {
            self.job(Job::Tell(What::AskGone { ask: asking.ask }));
        }
        if self.asks.is_empty() {
            self.report(if self.busy { "working" } else { "idle" });
            self.status(if self.busy { "working" } else { "idle" });
        }
    }

    // What the user does.

    /// Keys typed: whether to quit.
    fn typed(&mut self, bytes: &[u8]) -> bool {
        for key in self.keys.feed(bytes) {
            if key != Key::CtrlC {
                self.quit_armed = false;
            }
            match key {
                Key::Text(text) => {
                    if let Some(digit) = text.chars().next().and_then(|c| c.to_digit(10))
                        && text.len() == 1
                        && self.screen.input.is_empty()
                        && self.key_asked(digit as usize)
                    {
                        continue;
                    }
                    self.screen.input.push_str(&text);
                }
                Key::Enter => {
                    let line = std::mem::take(&mut self.screen.input);
                    self.submit(line);
                }
                Key::Back => drop(self.screen.input.pop()),
                Key::ClearLine => self.screen.input.clear(),
                Key::Esc => self.cancel(),
                Key::ShiftTab => self.next_mode(),
                Key::CtrlC if self.busy => self.cancel(),
                Key::CtrlC if !self.screen.input.is_empty() => self.screen.input.clear(),
                Key::CtrlC if self.quit_armed => return true,
                Key::CtrlC => {
                    self.quit_armed = true;
                    self.screen.print("\x1b[2mCtrl+C again to quit\x1b[0m\n");
                }
                Key::CtrlD if self.screen.input.is_empty() && !self.busy => return true,
                Key::CtrlD => {}
            }
        }
        self.screen.bottom();
        false
    }

    /// Send `line` as a prompt, or as the host's own command.
    fn submit(&mut self, line: String) {
        let line = line.trim().to_owned();
        if line.is_empty() {
            return;
        }
        if let Some(want) = line.strip_prefix("/model ") {
            self.switch_model(want.trim());
            return;
        }
        let Some(session) = self.session.clone() else {
            self.queue.push_back(line);
            return;
        };
        if self.busy {
            self.screen
                .print(&format!("\x1b[2m(queued) {line}\x1b[0m\n"));
            self.queue.push_back(line);
            return;
        }
        self.close_text();
        let id = self.next_id("u");
        self.log(json!({"id": id, "user": line}));
        self.screen.print(&format!(
            "\n\x1b[1m› {}\x1b[0m\n\n",
            line.replace('\n', "\n  ")
        ));
        self.busy = true;
        self.plan_id = None;
        self.report("working");
        self.status("working");
        let prompt = json!({"sessionId": session, "prompt": [{"type": "text", "text": line}]});
        self.request("session/prompt", prompt, Wait::Prompt);
    }

    fn turn_ended(&mut self, why: &str) {
        self.close_text();
        let id = self.next_id("s");
        self.log(json!({"id": id, "stop": why}));
        self.busy = false;
        while !self.asks.is_empty() {
            self.settle(0, cancelled(), "Cancelled", true);
        }
        self.job(Job::Tell(What::TurnEnd));
        self.report("idle");
        self.status("idle");
        if why == "cancelled" {
            self.screen.print("\x1b[2mStopped.\x1b[0m\n");
        }
        self.read_auto();
        if std::mem::take(&mut self.build) && why == "end_turn" {
            self.build_plan();
        } else if let Some(next) = self.queue.pop_front() {
            self.submit(next);
        }
    }

    /// Build the plan approved: in the agent's first mode (Cursor's
    /// Agent; Plan can't edit), as Cursor's own "Yes, build" does.
    fn build_plan(&mut self) {
        let first = self.modes.first().map(|(id, _)| id.clone());
        match (first, &self.session) {
            (Some(mode), Some(session)) if mode != self.mode => {
                let params = json!({"sessionId": session, "modeId": mode});
                self.after_mode = Some(BUILD.into());
                self.request("session/set_mode", params, Wait::Mode(mode));
            }
            _ => self.submit(BUILD.into()),
        }
    }

    fn cancel(&mut self) {
        if let Some(session) = self.session.clone().filter(|_| self.busy) {
            let params = json!({"sessionId": session});
            self.send(&json!({"jsonrpc": "2.0", "method": "session/cancel", "params": params}));
        }
    }

    fn next_mode(&mut self) {
        let Some(session) = self.session.clone() else {
            return;
        };
        let at = self.modes.iter().position(|(id, _)| *id == self.mode);
        let Some((next, _)) = self.modes.get(at.map_or(0, |i| (i + 1) % self.modes.len())) else {
            return;
        };
        let next = next.clone();
        let params = json!({"sessionId": session, "modeId": next});
        self.request("session/set_mode", params, Wait::Mode(next));
    }

    fn mode_now(&mut self, id: &str) {
        if self.mode != id {
            self.mode = id.to_owned();
            let name = self.mode_name().to_owned();
            self.log(json!({"mode": name}));
        }
        self.status(if self.busy { "working" } else { "idle" });
    }

    fn switch_model(&mut self, want: &str) {
        let Some(session) = self.session.clone() else {
            return;
        };
        match pick_model(&self.models, want) {
            Some(id) => {
                let id = id.to_owned();
                let params = json!({"sessionId": session, "modelId": id});
                self.request("session/set_model", params, Wait::Model(id));
            }
            None => self
                .screen
                .print(&format!("\x1b[2mNo model {want}\x1b[0m\n")),
        }
    }

    fn model_now(&mut self, id: &str) {
        self.model = id.to_owned();
        let name = self.model_name(id).to_owned();
        self.screen.print(&format!("\x1b[2mModel: {name}\x1b[0m\n"));
        self.log(json!({"model": name}));
        self.status(if self.busy { "working" } else { "idle" });
    }

    fn mode_name(&self) -> &str {
        (self.modes.iter())
            .find(|(id, _)| *id == self.mode)
            .map_or(&self.mode, |(_, name)| name)
    }

    fn model_name<'a>(&'a self, id: &'a str) -> &'a str {
        (self.models.iter())
            .find(|(m, _)| m == id)
            .map_or(id, |(_, name)| name)
    }

    // What goes out.

    fn next_id(&mut self, prefix: &str) -> String {
        self.n += 1;
        format!("{prefix}{}", self.n)
    }

    fn open_log(&mut self, id: &str) {
        let _ = std::fs::create_dir_all(&self.dir);
        let path = log_path(&self.dir, id);
        let fresh = !path.is_file();
        self.log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        if self.log.is_none() {
            self.say(&format!("Couldn't write the chat's log {}", path.display()));
        }
        // Ids go on from those the log holds, so a resumed chat's items
        // stay apart.
        self.n = self.n.max(lines_in(&path));
        if fresh {
            self.log(json!({"session": id, "cwd": self.cwd, "agent": self.name}));
        }
    }

    fn log(&mut self, mut line: Value) {
        if self.replaying && line.get("model").is_none() {
            return;
        }
        line["at"] = json!(now_ms());
        if let Some(log) = &mut self.log {
            let _ = writeln!(log, "{line}");
        }
    }

    fn note(&mut self, text: &str) {
        self.close_text();
        let id = self.next_id("n");
        self.log(json!({"id": id, "note": text}));
        self.say(text);
    }

    /// Something the host says on the pane.
    fn say(&mut self, text: &str) {
        self.screen.print(&format!("\x1b[2m{text}\x1b[0m\n"));
    }

    fn status(&mut self, state: &str) {
        let model = self.model_name(&self.model).to_owned();
        let mut row = format!("{STATUS}{} · {model} · {state}", self.mode_name());
        if self.offers_auto && self.auto_read {
            let auto = match self.auto {
                Some(true) => "on",
                Some(false) => "off",
                None => "unknown",
            };
            row.push_str(&format!(" · {}{auto}", super::AUTO));
        }
        self.state = state.to_owned();
        self.screen.status = row;
        self.screen.bottom();
    }

    fn tell_session(&mut self) {
        self.told = Instant::now();
        let Some(id) = &self.session else { return };
        let path = log_path(&self.dir, id).to_string_lossy().into_owned();
        self.job(Job::Tell(What::Session {
            kind: "path".into(),
            value: path,
        }));
    }

    /// Tell herdr the agent is in `state`, with the session first so the
    /// report names it.
    fn report(&mut self, state: &'static str) {
        if let Some(id) = &self.session {
            let value = log_path(&self.dir, id).to_string_lossy().into_owned();
            self.job(Job::Tell(What::Session {
                kind: "path".into(),
                value,
            }));
        }
        self.job(Job::Report(state));
    }

    fn job(&mut self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

/// What a tool call is called in the chat, as its log line reads
/// (`parse::tool_name`).
fn tool_name(tool: &Value) -> String {
    let title = tool["title"].as_str().unwrap_or_default();
    super::parse::tool_name(tool["kind"].as_str().unwrap_or_default(), title)
}

/// A permission's answer: `option` picked, none cancelled; and what it says.
fn permission_outcome(option: Option<&Value>) -> (Value, String) {
    match option.and_then(|o| Some((o["optionId"].as_str()?, o["name"].as_str()))) {
        Some((id, name)) => (
            json!({"outcome": {"outcome": "selected", "optionId": id}}),
            name.unwrap_or(id).to_owned(),
        ),
        None => (cancelled(), "Cancelled".into()),
    }
}

/// The option of `options` that `reply` picks: a choice by its index,
/// Allow the first that allows (once, before always), Deny the first that
/// rejects.
fn picked(options: &[Value], reply: AskReply) -> Option<&Value> {
    let kinds = match reply {
        AskReply::Choice(i) => return options.get(i),
        AskReply::Allow => ["allow_once", "allow_always"],
        AskReply::Deny | AskReply::Pass => ["reject_once", "reject_always"],
    };
    (kinds.iter()).find_map(|kind| options.iter().find(|o| o["kind"] == *kind))
}

/// The command that turns the agent's own approving on or off (Grok's).
const AUTO_COMMAND: &str = "always-approve";

/// Whether session `id` approves every tool itself, as Grok's
/// `_x.ai/sessions/list` `result` says (`yolo`); `None` when it doesn't.
fn auto_of(result: &Value, id: Option<&str>) -> Option<bool> {
    let id = id?;
    let sessions = (result["sessions"].as_array()).or(result["result"]["sessions"].as_array())?;
    let mine = |s: &&Value| s["sessionId"].as_str().or(s["id"].as_str()) == Some(id);
    sessions.iter().find(mine)?["yolo"].as_bool()
}

/// ACP permission option `o` as gerdr's cards offer it.
fn choice(o: &Value) -> Choice {
    let text = |key: &str| o[key].as_str().unwrap_or_default().to_owned();
    Choice {
        label: text("name"),
        kind: text("kind"),
    }
}

fn accepted() -> Value {
    json!({"outcome": {"outcome": "accepted"}})
}

fn skipped(why: &str) -> (Value, String) {
    (
        json!({"outcome": {"outcome": "skipped", "reason": why}}),
        "Skipped".into(),
    )
}

/// Cursor's question `q` as gerdr's cards ask it.
fn question(q: &Value) -> Question {
    let options = (q["options"].as_array().into_iter().flatten())
        .map(|o| QuestionOption {
            label: o["label"].as_str().unwrap_or_default().to_owned(),
            description: String::new(),
        })
        .collect();
    Question {
        question: q["prompt"].as_str().unwrap_or_default().to_owned(),
        header: String::new(),
        options,
        multi: q["allowMultiple"].as_bool().unwrap_or(false),
    }
}

/// The answer to questions `asked` that a card gave as `answers` (labels by
/// question, several joined by ", "). Cursor takes only its options' ids:
/// when the user wrote words of their own, the questions are skipped with
/// all the answers in words, so the agent still reads them.
fn answered(asked: &[Value], answers: &Answers) -> (Value, String) {
    let mut picked = Vec::new();
    let mut own_words = false;
    for q in asked {
        let said = answers.get(q["prompt"].as_str().unwrap_or_default());
        let options = q["options"].as_array().map_or(&[][..], Vec::as_slice);
        let id_of = |label: &str| {
            (options.iter())
                .find(|o| o["label"].as_str() == Some(label))
                .and_then(|o| o["id"].as_str())
        };
        let Some(said) = said else { continue };
        // The whole answer one option (a label with ", " in it), else each part.
        let ids: Option<Vec<&str>> = match id_of(said) {
            Some(id) => Some(vec![id]),
            None => said.split(", ").map(id_of).collect(),
        };
        match ids {
            Some(ids) => picked.push(json!({"questionId": q["id"], "selectedOptionIds": ids})),
            None => own_words = true,
        }
    }
    if own_words {
        let words: Vec<String> = (answers.iter()).map(|(q, a)| format!("{q} {a}")).collect();
        let why = format!("The user answered in their own words: {}", words.join("; "));
        return (
            json!({"outcome": {"outcome": "skipped", "reason": why}}),
            "Answered".into(),
        );
    }
    (
        json!({"outcome": {"outcome": "answered", "answers": picked}}),
        "Answered".into(),
    )
}

/// The model of `models` (id, name) that `want` names: by id, by an id that
/// goes on in brackets (`composer-2.5[fast=true]`), or by name.
fn pick_model<'a>(models: &'a [(String, String)], want: &str) -> Option<&'a str> {
    let by = |f: &dyn Fn(&(String, String)) -> bool| {
        models.iter().find(|m| f(m)).map(|(id, _)| id.as_str())
    };
    by(&|(id, _)| id == want)
        .or_else(|| {
            by(&|(id, _)| {
                id.strip_prefix(want)
                    .is_some_and(|rest| rest.starts_with('['))
            })
        })
        .or_else(|| by(&|(_, name)| name.eq_ignore_ascii_case(want)))
}

/// What a tool call's update says it gave: its content's text, else its
/// raw output's.
fn out_text(update: &Value) -> Option<String> {
    let texts: Vec<&str> = (update["content"].as_array().into_iter().flatten())
        .filter(|c| c["type"] == "content")
        .filter_map(|c| c["content"]["text"].as_str())
        .collect();
    if !texts.is_empty() {
        return Some(texts.join("\n"));
    }
    let raw = update.get("rawOutput")?;
    let fields: Vec<&str> = ["content", "stdout", "stderr", "error", "output"]
        .iter()
        .filter_map(|k| raw[*k].as_str())
        .filter(|s| !s.is_empty())
        .collect();
    match fields.is_empty() {
        true if raw.is_string() => raw.as_str().map(str::to_owned),
        true => None,
        false => Some(fields.join("\n")),
    }
}

/// How many lines file `path` holds.
fn lines_in(path: &Path) -> u64 {
    File::open(path).map_or(0, |f| BufReader::new(f).lines().count() as u64)
}

fn now_ms() -> i64 {
    (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH))
        .map_or(0, |d| d.as_millis() as i64)
}

fn spawn_lines(out: impl Read + Send + 'static, tx: Sender<Msg>) {
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            if let Ok(msg) = serde_json::from_str(&line)
                && tx.send(Msg::Agent(msg)).is_err()
            {
                return;
            }
        }
        let _ = tx.send(Msg::AgentGone);
    });
}

/// What the agent's server says on stderr, shown dim: why it failed.
fn spawn_stderr(err: Option<impl Read + Send + 'static>, tx: Sender<Msg>) {
    let Some(err) = err else { return };
    std::thread::spawn(move || {
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            let note = json!({"method": "gerdr/stderr", "params": {"line": line}});
            if tx.send(Msg::Agent(note)).is_err() {
                return;
            }
        }
    });
}

fn spawn_keys(tx: Sender<Msg>) {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        let mut stdin = std::io::stdin();
        loop {
            let read = stdin.read(&mut buf).unwrap_or(0);
            if tx.send(Msg::Keys(buf[..read].to_vec())).is_err() || read == 0 {
                return;
            }
        }
    });
}

/// The thread that tells gerdr and herdr, in order; none outside a herdr
/// pane.
fn spawn_jobs(name: &'static str) -> Option<Sender<Job>> {
    let pane = std::env::var("HERDR_PANE_ID")
        .ok()
        .filter(|p| !p.is_empty())?;
    let live = live::from_env();
    let (tx, rx) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        let mut session: Option<String> = None;
        for job in rx {
            match job {
                Job::Tell(what) => {
                    if let What::Session { value, .. } = &what {
                        session = Some(value.clone());
                    }
                    if let Some((socket, pane)) = &live {
                        let event = LiveEvent {
                            pane: pane.clone(),
                            agent: name.to_owned(),
                            at_ms: now_ms(),
                            what,
                        };
                        live::send(socket, &event);
                    }
                }
                Job::Report(state) => report(name, &pane, state, session.as_deref()),
            }
        }
    });
    Some(tx)
}

/// Tell herdr agent `name` in `pane` is in `state`, its chat's log at
/// `log`, resumed by `<name> --resume <id>`.
fn report(name: &str, pane: &str, state: &str, log: Option<&str>) {
    let mut cmd = Command::new("herdr");
    cmd.args([
        "pane",
        "report-agent",
        "--source",
        SOURCE,
        "--agent",
        name,
        "--state",
        state,
    ]);
    let id = log
        .and_then(|l| Path::new(l).file_stem())
        .map(|s| s.to_string_lossy().into_owned());
    if let (Some(log), Some(id)) = (log, &id) {
        cmd.args(["--agent-session-id", id, "--agent-session-path", log]);
    }
    cmd.arg(pane);
    if let Some(id) = &id {
        cmd.args(["--", name, "--resume", id]);
    }
    let _ = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

// The pane.

/// A key, as the host takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Key {
    Text(String),
    Enter,
    Back,
    ClearLine,
    Esc,
    ShiftTab,
    CtrlC,
    CtrlD,
}

/// Bytes typed, into keys: what a paste holds is text, line breaks kept.
#[derive(Default)]
struct Keys {
    pasting: bool,
    /// The start of a paste's end mark, or of a character, not all come.
    rest: Vec<u8>,
}

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";

impl Keys {
    fn feed(&mut self, bytes: &[u8]) -> Vec<Key> {
        let mut bytes = std::mem::take(&mut self.rest)
            .into_iter()
            .chain(bytes.iter().copied())
            .collect::<Vec<_>>();
        let mut keys = Vec::new();
        let mut text = Vec::new();
        let flush = |text: &mut Vec<u8>, keys: &mut Vec<Key>| {
            if !text.is_empty() {
                keys.push(Key::Text(
                    String::from_utf8_lossy(&std::mem::take(text)).into_owned(),
                ));
            }
        };
        let mut i = 0;
        while i < bytes.len() {
            if self.pasting {
                match find(&bytes[i..], PASTE_END) {
                    Some(at) => {
                        text.extend(
                            bytes[i..i + at]
                                .iter()
                                .map(|&b| if b == b'\r' { b'\n' } else { b }),
                        );
                        i += at + PASTE_END.len();
                        self.pasting = false;
                    }
                    None => {
                        // The end mark may come cut: keep what could be its start.
                        let keep = (1..PASTE_END.len())
                            .rev()
                            .find(|&n| bytes.ends_with(&PASTE_END[..n]))
                            .unwrap_or(0);
                        let end = bytes.len() - keep;
                        text.extend(
                            bytes[i..end]
                                .iter()
                                .map(|&b| if b == b'\r' { b'\n' } else { b }),
                        );
                        self.rest = bytes.split_off(end);
                        flush(&mut text, &mut keys);
                        return keys;
                    }
                }
                continue;
            }
            let b = bytes[i];
            if b == 0x1b {
                let seq = &bytes[i..];
                if seq.starts_with(PASTE_START) {
                    i += PASTE_START.len();
                    self.pasting = true;
                    continue;
                }
                flush(&mut text, &mut keys);
                if seq == [0x1b] {
                    keys.push(Key::Esc);
                    i += 1;
                    continue;
                }
                if seq.starts_with(b"\x1b[Z") {
                    keys.push(Key::ShiftTab);
                    i += 3;
                    continue;
                }
                // Another sequence: skipped to its last byte.
                let len = match seq.get(1) {
                    Some(b'[' | b'O') => (seq[2..].iter().position(|c| (0x40..=0x7e).contains(c)))
                        .map_or(seq.len(), |p| p + 3),
                    Some(_) => 2,
                    None => 1,
                };
                i += len;
                continue;
            }
            let key = match b {
                b'\r' | b'\n' => Some(Key::Enter),
                0x7f | 0x08 => Some(Key::Back),
                0x15 => Some(Key::ClearLine),
                0x03 => Some(Key::CtrlC),
                0x04 => Some(Key::CtrlD),
                b if b < 0x20 => None,
                _ => {
                    text.push(b);
                    i += 1;
                    continue;
                }
            };
            flush(&mut text, &mut keys);
            keys.extend(key);
            i += 1;
        }
        flush(&mut text, &mut keys);
        keys
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// The pane: the chat scrolls above a status row and an input row.
struct Screen {
    saved: Option<libc::termios>,
    rows: u16,
    cols: u16,
    status: String,
    input: String,
    /// The last thing printed ended a line.
    at_start: bool,
}

impl Screen {
    fn open() -> Self {
        let saved = raw_mode();
        let (rows, cols) = size();
        let mut screen = Self {
            saved,
            rows,
            cols,
            status: String::new(),
            input: String::new(),
            at_start: true,
        };
        // Bracketed paste, the screen cleared, the chat's rows set apart.
        screen.write("\x1b[?2004h\x1b[2J");
        screen.region();
        screen
    }

    fn region(&mut self) {
        let chat = self.rows.saturating_sub(2).max(1);
        self.write(&format!("\x1b[1;{chat}r\x1b[{chat};1H\x1b7"));
        self.bottom();
    }

    fn resized(&mut self) {
        let now = size();
        if now != (self.rows, self.cols) {
            // The status and input rows where they were go: the chat's
            // rows can't be drawn again, so its text stays as it is. A
            // narrower terminal wraps them onto more rows, which go too.
            let old = usize::from(self.cols.max(4));
            let drawn = [
                fit_status(&self.status, old).chars().count(),
                (self.input.chars().count() + 2).min(old),
            ];
            let (status, input) = (self.rows.saturating_sub(1).max(1), self.rows.max(1));
            self.write(&format!("\x1b[{status};1H\x1b[2K\x1b[{input};1H\x1b[2K"));
            (self.rows, self.cols) = now;
            let extra = wrapped_extra(drawn, usize::from(self.cols.max(4)));
            let status = usize::from(self.rows.saturating_sub(1).max(1));
            let from = status.saturating_sub(extra).max(1);
            self.write(&format!("\x1b[{from};1H\x1b[J"));
            self.region();
        }
    }

    /// Print `text` at the end of the chat.
    fn print(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.at_start = text.ends_with('\n');
        self.write(&format!("\x1b8{text}\x1b7"));
        self.bottom();
    }

    /// End the line printed last, if it isn't.
    fn end_line(&mut self) {
        if !self.at_start {
            self.print("\n");
        }
    }

    /// The status and input rows drawn again, the cursor at the input's end.
    fn bottom(&mut self) {
        let width = usize::from(self.cols.max(4));
        let status = fit_status(&self.status, width);
        let shown = self.input.replace('\n', "⏎");
        let room = width - 2;
        let count = shown.chars().count();
        let input: String = shown.chars().skip(count.saturating_sub(room - 1)).collect();
        let (status_row, input_row) = (self.rows.saturating_sub(1).max(1), self.rows.max(1));
        self.write(&format!(
            "\x1b[{status_row};1H\x1b[2K\x1b[2m{status}\x1b[0m\x1b[{input_row};1H\x1b[2K› {input}"
        ));
    }

    fn write(&mut self, text: &str) {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(text.as_bytes());
        let _ = out.flush();
    }

    fn close(&mut self) {
        self.write(&format!("\x1b[r\x1b[?2004l\x1b[{};1H\r\n", self.rows));
        if let Some(saved) = self.saved.take() {
            // SAFETY: restores the terminal settings read at `raw_mode`.
            unsafe { libc::tcsetattr(0, libc::TCSANOW, &saved) };
        }
    }
}

/// How many more rows than one each the rows `drawn` (their widths)
/// take once wrapped at `width`.
fn wrapped_extra(drawn: [usize; 2], width: usize) -> usize {
    drawn.iter().map(|w| w.max(&1).div_ceil(width) - 1).sum()
}

/// `status` cut to `width` characters: its model part shortened first, so
/// the parts gerdr reads past it (state, auto-approve) stay whole.
fn fit_status(status: &str, width: usize) -> String {
    let over = status.chars().count().saturating_sub(width);
    if over == 0 {
        return status.to_owned();
    }
    let mut parts: Vec<String> = status.split(" · ").map(str::to_owned).collect();
    // The first part is `── ACP`, then the mode, then the model.
    if let Some(model) = parts.get_mut(2) {
        let keep = model.chars().count().saturating_sub(over + 1).max(1);
        *model = model.chars().take(keep).chain(['…']).collect();
    }
    parts.join(" · ").chars().take(width).collect()
}

/// The pane's terminal set to give each key as it comes, unechoed, Ctrl+C
/// as a key: its settings before, to put back. None when it isn't one.
fn raw_mode() -> Option<libc::termios> {
    // SAFETY: tcgetattr fills the struct; it is read only when that worked.
    let mut term: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(0, &mut term) } != 0 {
        return None;
    }
    let saved = term;
    term.c_lflag &= !(libc::ICANON | libc::ECHO | libc::ISIG | libc::IEXTEN);
    term.c_iflag &= !(libc::IXON | libc::ICRNL);
    term.c_cc[libc::VMIN] = 1;
    term.c_cc[libc::VTIME] = 0;
    // SAFETY: sets settings read from the same terminal, changed above.
    unsafe { libc::tcsetattr(0, libc::TCSANOW, &term) };
    Some(saved)
}

/// The pane's rows and columns.
fn size() -> (u16, u16) {
    // SAFETY: TIOCGWINSZ fills a winsize; it is read only when that worked.
    let mut ws: libc::winsize = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut ws) } == 0;
    match ok && ws.ws_row > 0 {
        true => (ws.ws_row, ws.ws_col),
        false => (24, 80),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rows_wrapped_narrower_take_more_rows() {
        assert_eq!(super::wrapped_extra([51, 2], 80), 0);
        assert_eq!(super::wrapped_extra([51, 2], 48), 1);
        assert_eq!(super::wrapped_extra([80, 80], 30), 4);
    }

    #[test]
    fn a_narrow_status_row_shortens_its_model_first() {
        let row = "── ACP · Agent · Grok 4.7 · idle · auto-approve off";
        assert_eq!(super::fit_status(row, 60), row);
        assert_eq!(
            super::fit_status(row, 48),
            "── ACP · Agent · Grok… · idle · auto-approve off"
        );
        assert_eq!(super::fit_status(row, 10).chars().count(), 10);
    }

    use super::*;

    #[test]
    fn a_cards_answers_go_back_as_cursors_option_ids() {
        let asked = [
            json!({"id": "c", "prompt": "Colour?", "options": [{"id": "r", "label": "red"}, {"id": "b", "label": "blue"}]}),
            json!({"id": "f", "prompt": "Fruits?", "allowMultiple": true,
                "options": [{"id": "a", "label": "apple"}, {"id": "p", "label": "pear"}]}),
        ];
        assert!(question(&asked[1]).multi);
        let answers = Answers::from([
            ("Colour?".to_owned(), "blue".to_owned()),
            ("Fruits?".to_owned(), "apple, pear".to_owned()),
        ]);
        let (result, _) = answered(&asked, &answers);
        assert_eq!(
            result,
            json!({"outcome": {"outcome": "answered", "answers": [
                {"questionId": "c", "selectedOptionIds": ["b"]},
                {"questionId": "f", "selectedOptionIds": ["a", "p"]},
            ]}})
        );
        // Words of the user's own: Cursor can't take them as ids.
        let answers = Answers::from([("Colour?".to_owned(), "teal".to_owned())]);
        let (result, _) = answered(&asked, &answers);
        assert_eq!(result["outcome"]["outcome"], "skipped");
        assert!(
            result["outcome"]["reason"]
                .as_str()
                .unwrap()
                .contains("Colour? teal")
        );
    }

    /// Grok's shell ask (agent-host 2.0.9): its allow-always comes first.
    fn grok_shell_options() -> Vec<Value> {
        let o =
            |id: &str, name: &str, kind: &str| json!({"optionId": id, "name": name, "kind": kind});
        vec![
            o(
                "always-allow",
                "Yes, and don't ask again for bash commands",
                "allow_always",
            ),
            o("allow-once", "Yes, proceed", "allow_once"),
            o(
                "reject-once",
                "No, and tell Grok what to do differently",
                "reject_once",
            ),
            o(
                "reject-always",
                "No, and don't ask again for this command",
                "reject_always",
            ),
        ]
    }

    #[test]
    fn a_permission_answer_picks_its_option_by_kind_or_index() {
        let options = grok_shell_options();
        let id =
            |reply| permission_outcome(picked(&options, reply)).0["outcome"]["optionId"].clone();
        // Allow never takes the first by place: it allows once.
        assert_eq!(id(AskReply::Allow), "allow-once");
        assert_eq!(id(AskReply::Deny), "reject-once");
        assert_eq!(id(AskReply::Choice(0)), "always-allow");
        assert_eq!(id(AskReply::Choice(3)), "reject-always");
        // A choice past the list cancels, never picks another.
        let (result, said) = permission_outcome(picked(&options, AskReply::Choice(4)));
        assert_eq!((result, said.as_str()), (cancelled(), "Cancelled"));
        // The card offers them in the agent's order and words.
        let choices: Vec<Choice> = options.iter().map(choice).collect();
        assert_eq!(
            choices[0].label,
            "Yes, and don't ask again for bash commands"
        );
        assert!(choices[1].allows_once() && choices[2].rejects_once());
    }

    #[test]
    fn whether_the_agent_approves_itself_is_its_sessions_yolo() {
        let listed = json!({"sessions": [
            {"sessionId": "a", "yolo": true},
            {"sessionId": "b", "yolo": false},
        ]});
        assert_eq!(auto_of(&listed, Some("a")), Some(true));
        assert_eq!(auto_of(&listed, Some("b")), Some(false));
        assert_eq!(auto_of(&json!({"result": listed}), Some("a")), Some(true));
        assert_eq!(auto_of(&listed, Some("c")), None);
        assert_eq!(auto_of(&listed, None), None);
    }

    #[test]
    fn its_command_line_is_the_tuis() {
        let args = |a: &[&str]| Args::parse(a.iter().map(|s| (*s).to_owned()));
        assert_eq!(
            args(&[
                "--trust",
                "--model",
                "composer-2.5",
                "--add-dir",
                "/x",
                "--",
                "do",
                "it"
            ]),
            Ok(Args {
                resume: None,
                model: Some("composer-2.5".into()),
                id_file: None,
                prompt: Some("do it".into())
            })
        );
        assert_eq!(
            args(&["--resume", "abc"]).unwrap().resume.as_deref(),
            Some("abc")
        );
        let id_file = args(&["--id-file", "/p/s.session"]).unwrap().id_file;
        assert_eq!(id_file, Some(PathBuf::from("/p/s.session")));
        let kept = std::env::temp_dir().join(format!("gerdr-acp-id-{}", std::process::id()));
        std::fs::write(&kept, "abc\n").unwrap();
        let again = args(&["--id-file", &kept.to_string_lossy(), "--", "go"]).unwrap();
        std::fs::remove_file(&kept).unwrap();
        assert_eq!((again.resume.as_deref(), again.prompt), (Some("abc"), None));
        assert!(args(&["--help"]).is_err());
    }

    #[test]
    fn a_paste_keeps_its_lines_and_enter_sends() {
        let mut keys = Keys::default();
        let got = keys.feed(b"\x1b[200~one\rtwo\x1b[20");
        assert_eq!(got, vec![Key::Text("one\ntwo".into())]);
        let got = keys.feed(b"1~\r\x1b[Z\x1b");
        assert_eq!(got, vec![Key::Enter, Key::ShiftTab, Key::Esc]);
        assert_eq!(
            keys.feed(b"h\x1b[Ai\x7f\x03"),
            vec![
                Key::Text("h".into()),
                Key::Text("i".into()),
                Key::Back,
                Key::CtrlC
            ]
        );
    }

    #[test]
    fn a_model_is_picked_by_id_its_base_or_its_name() {
        let models = vec![
            (
                "composer-2.5[fast=true]".to_owned(),
                "composer-2.5".to_owned(),
            ),
            ("default[]".to_owned(), "Auto".to_owned()),
        ];
        assert_eq!(
            pick_model(&models, "composer-2.5[fast=true]"),
            Some("composer-2.5[fast=true]")
        );
        assert_eq!(
            pick_model(&models, "composer-2.5"),
            Some("composer-2.5[fast=true]")
        );
        assert_eq!(pick_model(&models, "auto"), Some("default[]"));
        assert_eq!(pick_model(&models, "gpt"), None);
    }

    #[test]
    fn a_tools_output_is_its_text_else_its_raw_output() {
        let update = json!({"rawOutput": {"exitCode": 0, "stdout": "a.txt\n", "stderr": ""}});
        assert_eq!(out_text(&update).as_deref(), Some("a.txt\n"));
        let update =
            json!({"content": [{"type": "content", "content": {"type": "text", "text": "hi"}}]});
        assert_eq!(out_text(&update).as_deref(), Some("hi"));
    }
}
