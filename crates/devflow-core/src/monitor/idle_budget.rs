//! The idle budget in force for a stream stage, chosen by what is running (#362).
//!
//! One idle window plus a per-stage extension counter used to judge every
//! silence. A silent subagent and a hung stream looked the same to it, and the
//! counter ran out on healthy stages (#352). Here each open item (a tool call
//! without its result, a subagent task without a terminal status) has a class
//! and a raw limit, the largest limit wins (D-06), and the winner bounds one
//! continuous silence, never the stage (D-08).
//!
//! Everything here is pure: no clock, no environment, no I/O. The live loop in
//! `drive_stream_io` and the replays drive the same functions (D-14), with the
//! offsets since the stream started passed in as [`Duration`]s.

use crate::agent_result::bound_text;
use std::collections::{HashMap, HashSet};
use std::time::Duration;
use tracing::info;

/// The margin added to a Bash call's declared `timeout`, for the CLI's own
/// overhead around the command (D-05, #352).
pub(crate) const BASH_TIMEOUT_MARGIN: Duration = Duration::from_secs(60);

/// The timeout Claude's Bash tool applies when the call declares none
/// (D-05, #352).
pub(crate) const BASH_DEFAULT_TIMEOUT: Duration = Duration::from_secs(120);

/// The margin added to an `api_retry` event's `retry_delay_ms` (D-05, #352).
pub(crate) const API_RETRY_MARGIN: Duration = Duration::from_secs(120);

/// The budget of an item whose length nothing declares: a subagent task, a tool
/// call other than Bash (D-05, #352).
///
/// Also the ceiling for every raw limit taken from an agent-declared value
/// (a Bash `timeout`, an `api_retry` delay): the agent writes those numbers, so
/// none may set a budget above this one (review #1). The largest declared Bash
/// timeout measured is 1550000 ms, 1610 s with its margin, under the ceiling.
pub(crate) const EXTENDED_BUDGET: Duration = Duration::from_secs(1800);

/// The bound on each agent-supplied tool name or id in a kill text, counted as
/// Unicode scalar values (D-10, #362-3).
pub(crate) const MAX_TEXT_FIELD_CHARS: usize = 64;

/// The most open items one tracker holds across calls, tasks, attached
/// partway items and background entries. Bounds the memory a stream that
/// opens items forever can take; past it the budget in force is the extended
/// one, naming `untracked items`, never a shorter one (RESEARCH Security).
pub(crate) const MAX_TRACKED_ITEMS: usize = 4096;

/// The most call ids one tracker remembers as seen. Bounds the memory a stream
/// that opens and closes calls forever can take; past it the budget in force
/// is the extended one, naming `untracked items` (RESEARCH Security).
pub(crate) const MAX_SEEN_IDS: usize = 65536;

/// The most distinct unknown-event labels one tracker logs.
const MAX_LOGGED_UNKNOWN_LABELS: usize = 32;

/// The characters of an agent-written id, name or label a tracker stores.
const MAX_STORED_CHARS: usize = 256;

/// The top-level event types the tracker knows (D-11). `tool_progress` is
/// liveness only; `stream_event` (partial messages) and `command_lifecycle`
/// carry no running work. Any other type extends the silence after it.
const KNOWN_EVENT_TYPES: &[&str] = &[
    "assistant",
    "user",
    "result",
    "system",
    "rate_limit_event",
    "tool_progress",
    "stream_event",
    "command_lifecycle",
];

/// The `system` subtypes the tracker knows. `vcs_state_changed`,
/// `permission_denied` and `commands_changed` are rare and carry no running
/// work (RESEARCH A3). Any other subtype extends the silence after it.
const KNOWN_SYSTEM_SUBTYPES: &[&str] = &[
    "init",
    "hook_started",
    "hook_response",
    "thinking_tokens",
    "task_started",
    "task_progress",
    "task_updated",
    "task_notification",
    "background_tasks_changed",
    "status",
    "compact_boundary",
    "api_retry",
    "vcs_state_changed",
    "permission_denied",
    "commands_changed",
];

/// The tools whose calls finish in the time of a reply: short wherever they
/// run (D-07).
const SHORT_TOOLS: &[&str] = &[
    "Read",
    "Edit",
    "Write",
    "Grep",
    "Glob",
    "Skill",
    "ToolSearch",
];

/// The last `__`-separated segment of DevFlow's question tool under any MCP
/// server name: the call returns when the operator answers, and the question
/// gate's own hold covers that wait (D-07).
const DEVFLOW_ASK_TOOL: &str = "devflow_ask";

/// The class of the budget in force, named in every idle kill (D-10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BudgetClass {
    /// Nothing is open: the short budget, the operator's
    /// `DEVFLOW_CLAUDE_IDLE_TIMEOUT_SECS`.
    Short,
    /// A call that declares how long it may run: a Bash call's `timeout` plus
    /// its margin.
    Bounded,
    /// Work whose length nothing declares: a subagent task, an MCP or other
    /// tool call.
    Extended,
    /// An open question gate holds the stage while the operator decides.
    QuestionHold,
    /// An agent whose stream carries no item vocabulary keeps the one idle
    /// window (D-01).
    SingleWindow,
}

impl BudgetClass {
    /// The key the on-disk idle-timeout record stores.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Short => "short",
            Self::Bounded => "bounded",
            Self::Extended => "extended",
            Self::QuestionHold => "question_hold",
            Self::SingleWindow => "single_window",
        }
    }

    /// The words kill texts and gate reasons print.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Short => "short",
            Self::Bounded => "bounded",
            Self::Extended => "extended",
            Self::QuestionHold => "question hold",
            Self::SingleWindow => "single window",
        }
    }
}

/// The budgets every class is computed from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IdleBudgets {
    /// The budget with nothing open, and the floor under every class.
    pub(crate) short: Duration,
    /// See [`BASH_TIMEOUT_MARGIN`].
    pub(crate) bash_margin: Duration,
    /// See [`BASH_DEFAULT_TIMEOUT`].
    pub(crate) bash_default: Duration,
    /// See [`API_RETRY_MARGIN`].
    pub(crate) retry_margin: Duration,
    /// See [`EXTENDED_BUDGET`].
    pub(crate) extended: Duration,
}

impl IdleBudgets {
    /// The budgets for a stage whose short budget is `short`.
    pub(crate) fn new(short: Duration) -> Self {
        Self {
            short,
            bash_margin: BASH_TIMEOUT_MARGIN,
            bash_default: BASH_DEFAULT_TIMEOUT,
            retry_margin: API_RETRY_MARGIN,
            extended: EXTENDED_BUDGET,
        }
    }
}

/// The open item that set a budget, as a kill text names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenItem {
    /// A call's tool name, or `task {task_type}` for a task.
    pub(crate) label: String,
    /// The call's `id` or the task's `task_id`.
    pub(crate) id: Option<String>,
    /// When the item opened, as an offset from the start of the stream.
    pub(crate) opened_at: Duration,
}

impl OpenItem {
    /// `{label} {id}, age {secs}s` at offset `at`, each agent-supplied field
    /// bounded to [`MAX_TEXT_FIELD_CHARS`] with control characters replaced.
    pub(crate) fn describe(&self, at: Duration) -> String {
        let mut text = bound_text(&self.label, MAX_TEXT_FIELD_CHARS);
        if let Some(id) = &self.id {
            text.push(' ');
            text.push_str(&bound_text(id, MAX_TEXT_FIELD_CHARS));
        }
        let age = at.saturating_sub(self.opened_at).as_secs();
        format!("{text}, age {age}s")
    }
}

/// `open: {item}` or `nothing open`.
fn open_text(item: Option<&OpenItem>, at: Duration) -> String {
    item.map_or_else(
        || "nothing open".to_string(),
        |item| format!("open: {}", item.describe(at)),
    )
}

/// `{label} budget {n}s, silent {n}s, {open text}`, every value the floor of
/// its Duration.
fn kill_text(
    class: BudgetClass,
    budget: Duration,
    silence: Duration,
    item: Option<&OpenItem>,
    at: Duration,
) -> String {
    format!(
        "{} budget {}s, silent {}s, {}",
        class.label(),
        budget.as_secs(),
        silence.as_secs(),
        open_text(item, at)
    )
}

/// The budget in force: its class, its limit on one continuous silence, and
/// the item that set it (none when nothing is open).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Budget {
    pub(crate) class: BudgetClass,
    pub(crate) limit: Duration,
    pub(crate) item: Option<OpenItem>,
}

impl Budget {
    /// The budget with nothing open.
    fn short(budgets: &IdleBudgets) -> Self {
        Self {
            class: BudgetClass::Short,
            limit: budgets.short,
            item: None,
        }
    }

    /// The text a kill under this budget would print after `silence`, at
    /// offset `at`.
    pub(crate) fn describe(&self, silence: Duration, at: Duration) -> String {
        kill_text(self.class, self.limit, silence, self.item.as_ref(), at)
    }
}

/// An idle kill: what was in force and how long the silence lasted (D-10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IdleKill {
    pub(crate) class: BudgetClass,
    pub(crate) budget: Duration,
    pub(crate) silence: Duration,
    pub(crate) item: Option<OpenItem>,
    /// The offset from the start of the stream when the kill was decided.
    pub(crate) at: Duration,
}

impl IdleKill {
    /// `{label} budget {n}s, silent {n}s, {open text}`.
    pub(crate) fn text(&self) -> String {
        kill_text(
            self.class,
            self.budget,
            self.silence,
            self.item.as_ref(),
            self.at,
        )
    }

    /// `open: {item}` or `nothing open`, as the record's `open_item` stores it.
    pub(crate) fn open_text(&self) -> String {
        open_text(self.item.as_ref(), self.at)
    }
}

/// What a wake of the idle loop decides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wake {
    /// Wait this long more before judging again.
    Wait(Duration),
    /// The silence reached the budget in force.
    Kill(IdleKill),
}

/// The item an open question gate `id` names, opened when the silence began.
fn question_gate_item(id: &str, silence: Duration, now: Duration) -> OpenItem {
    OpenItem {
        label: "question gate".to_string(),
        id: Some(id.to_string()),
        opened_at: now.saturating_sub(silence),
    }
}

/// Judge a wake. `hold` is the stage's open question gate and its bound, read
/// at this wake; `now` is the offset from the start of the stream.
///
/// A [`BudgetClass::SingleWindow`] budget keeps the one window's arithmetic
/// (D-01): a hold extends the window up to its bound and never shortens it.
/// With a bound at least the window, a hold inside its bound waits one more
/// full window and a wake past the bound kills naming the gate; with a window
/// longer than the bound, the window runs its full length and its kill names
/// the gate (#378); with no hold the window kills. Every
/// other class is judged by the larger of its budget and the question bound
/// (D-05), and waits at most its class budget so a gate that closes is
/// noticed within one window.
pub(crate) fn judge_wake(
    budget: &Budget,
    hold: Option<(&str, Duration)>,
    silence: Duration,
    now: Duration,
) -> Wake {
    let kill = |class, limit, item| {
        Wake::Kill(IdleKill {
            class,
            budget: limit,
            silence,
            item,
            at: now,
        })
    };
    if budget.class == BudgetClass::SingleWindow {
        return match hold {
            Some((_, bound)) if silence < bound && bound >= budget.limit => {
                Wake::Wait(budget.limit)
            }
            Some((_, _)) if silence < budget.limit => Wake::Wait(budget.limit - silence),
            Some((id, _)) => kill(
                BudgetClass::SingleWindow,
                budget.limit,
                Some(question_gate_item(id, silence, now)),
            ),
            None if silence >= budget.limit => kill(BudgetClass::SingleWindow, budget.limit, None),
            None => Wake::Wait(budget.limit - silence),
        };
    }
    let (class, limit, item) = match hold {
        Some((id, bound)) if bound > budget.limit => (
            BudgetClass::QuestionHold,
            bound,
            Some(question_gate_item(id, silence, now)),
        ),
        _ => (budget.class, budget.limit, budget.item.clone()),
    };
    if silence >= limit {
        return kill(class, limit, item);
    }
    Wake::Wait((limit - silence).min(budget.limit))
}

/// How long the loop waits after a line: the budget in force, or the short
/// budget once the close rule has fired, whatever is still open (review #2).
pub(crate) fn next_wait(budget: &Budget, budgets: &IdleBudgets, close_signalled: bool) -> Duration {
    if close_signalled {
        budgets.short
    } else {
        budget.limit
    }
}

/// A tool call seen without its result.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenCall {
    /// The tool name; `None` when the `tool_use` carried no string name.
    name: Option<String>,
    /// The declared `input.timeout`, in milliseconds.
    timeout_ms: Option<u64>,
    /// The declared `input.run_in_background`.
    run_in_background: Option<bool>,
    opened_at: Duration,
    seq: u64,
}

/// A subagent or background task without a terminal status.
#[derive(Debug, Clone, PartialEq, Eq)]
struct OpenTask {
    /// The first `task_type` seen (`task_progress` carries none).
    task_type: Option<String>,
    /// The `tool_use_id` of the call that started the task.
    tool_use_id: Option<String>,
    opened_at: Duration,
    seq: u64,
}

/// When an item opened, and its open sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Opened {
    at: Duration,
    seq: u64,
}

/// An entry of the last readable `background_tasks_changed` list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct BackgroundEntry {
    /// The first `task_type` listed for the id.
    task_type: Option<String>,
    opened: Opened,
}

/// An extended item that covers only the silence after the line that opened
/// it: the next known line clears it and a later one replaces it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Transient {
    item: OpenItem,
    seq: u64,
}

/// A pending `api_retry`: the declared `retry_delay_ms`, if readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PendingRetry {
    delay_ms: Option<u64>,
    opened: Opened,
}

/// One open item as selection weighs it: its class, raw limit, the item a
/// kill names, and its open sequence.
type Candidate = (BudgetClass, Duration, OpenItem, u64);

/// The open items of one stream, fed the events `CloseRule` parses.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct IdleTracker {
    calls: HashMap<String, OpenCall>,
    /// Every call id ever opened, so a later line can tell a call never seen
    /// from one already closed (review #6).
    seen_calls: HashSet<String>,
    tasks: HashMap<String, OpenTask>,
    /// Calls a line names as its `parent_tool_use_id` that the tracker never
    /// saw open: the monitor joined that work partway (D-07, review #6). Each
    /// is extended until a `tool_result` for its id.
    attached: HashMap<String, Opened>,
    /// The background list, one rule shared with the Python model of
    /// 54.2-02 (review #7). Each readable snapshot (`tasks` is an array)
    /// replaces the membership: an id still listed keeps its open time and
    /// sequence, a newly listed id takes the line's offset and the next
    /// sequence, an unlisted id is dropped. A terminal `task_notification` or
    /// `task_updated` removes its id. At selection an id that is also a
    /// tracked task is skipped, so the task's own rule decides (the
    /// `local_bash` link included); every other entry is extended, labelled
    /// `task {task_type}` or `task untyped`, because a snapshot entry carries
    /// no `tool_use_id` to link to a call.
    background: HashMap<String, BackgroundEntry>,
    /// Set while consecutive snapshots hold an entry without a string
    /// `task_id`: one extended `task untyped` item with no id.
    background_idless: Option<Opened>,
    /// Set by a snapshot whose `tasks` is missing or not an array: one
    /// extended `background tasks unreadable` item, cleared by the next
    /// readable snapshot.
    background_unreadable: Option<Opened>,
    /// The item extending the silence after an unknown event, a `tool_use`
    /// without an id, or a `tool_result` for a call never opened.
    transient: Option<Transient>,
    /// The last `api_retry`, until the next `assistant`, `user` or `result`
    /// line.
    retry: Option<PendingRetry>,
    /// Set from `status` `compacting` until `compact_boundary` or another
    /// status.
    compaction: Option<Opened>,
    /// Set, for good, when an insert would pass [`MAX_TRACKED_ITEMS`] or
    /// [`MAX_SEEN_IDS`]: an extended `untracked items` item.
    overflow: Option<Opened>,
    /// The open sequence: each newly opened item takes the next value, so a
    /// tie names the item opened latest.
    next_seq: u64,
    /// The unknown-event labels already logged, at most
    /// [`MAX_LOGGED_UNKNOWN_LABELS`].
    logged_unknown: HashSet<String>,
}

impl IdleTracker {
    /// Fold one parsed stream event, seen at offset `at`, into the open items.
    ///
    /// Every field is read typed, so a value of the wrong type reads as absent.
    /// An unknown event extends the silence after it and changes nothing else;
    /// a known one ends that extension before its own content is read.
    pub(crate) fn observe(&mut self, event: &serde_json::Value, at: Duration) {
        self.observe_parent(event, at);
        if let Some(label) = unknown_event_label(event) {
            self.unknown_event(&label, at);
            return;
        }
        self.transient = None;
        match event.get("type").and_then(serde_json::Value::as_str) {
            Some("assistant" | "user") => {
                self.retry = None;
                self.observe_content(event, at);
            }
            Some("result") => self.retry = None,
            Some("system") => self.observe_system(event, at),
            _ => {}
        }
    }

    /// The next open sequence number.
    fn take_seq(&mut self) -> u64 {
        let seq = self.next_seq;
        self.next_seq += 1;
        seq
    }

    /// An item opening now, at offset `at`.
    fn open(&mut self, at: Duration) -> Opened {
        Opened {
            at,
            seq: self.take_seq(),
        }
    }

    /// The open items held in maps, counted against [`MAX_TRACKED_ITEMS`].
    fn tracked_items(&self) -> usize {
        self.calls.len() + self.tasks.len() + self.attached.len() + self.background.len()
    }

    /// Whether one more item fits under [`MAX_TRACKED_ITEMS`]; when it does
    /// not, the tracker overflows.
    fn has_room(&mut self, at: Duration) -> bool {
        if self.tracked_items() < MAX_TRACKED_ITEMS {
            return true;
        }
        self.overflowed(at);
        false
    }

    /// Mark the tracker overflowed, once.
    fn overflowed(&mut self, at: Duration) {
        if self.overflow.is_none() {
            self.overflow = Some(self.open(at));
        }
    }

    /// Replace the transient item with an extended `label` opened at `at`.
    fn set_transient(&mut self, label: &str, id: Option<&str>, at: Duration) {
        let item = OpenItem {
            label: cut(label).to_string(),
            id: id.map(|id| cut(id).to_string()),
            opened_at: at,
        };
        let seq = self.take_seq();
        self.transient = Some(Transient { item, seq });
    }

    /// Extend the silence after an unknown event, logging each new label
    /// once while fewer than [`MAX_LOGGED_UNKNOWN_LABELS`] are logged.
    fn unknown_event(&mut self, label: &str, at: Duration) {
        let label = cut(label);
        if self.logged_unknown.len() < MAX_LOGGED_UNKNOWN_LABELS
            && self.logged_unknown.insert(label.to_string())
        {
            let shown = bound_text(label, MAX_TEXT_FIELD_CHARS);
            info!("unknown stream event {shown}: the silence after it gets the extended budget");
        }
        self.set_transient(label, None, at);
    }

    /// A line under a parent call the tracker never saw opens an attached
    /// partway item for that parent. A `tool_progress`'s own `tool_use_id`
    /// (`…-heartbeat-N`) never opens anything (Pitfall 1).
    fn observe_parent(&mut self, event: &serde_json::Value, at: Duration) {
        let Some(parent) = event
            .get("parent_tool_use_id")
            .and_then(serde_json::Value::as_str)
            .map(cut)
        else {
            return;
        };
        if self.seen_calls.contains(parent) || self.attached.contains_key(parent) {
            return;
        }
        if self.has_room(at) {
            let opened = self.open(at);
            self.attached.insert(parent.to_string(), opened);
        }
    }

    /// Open a call for every `tool_use` block and close the call each
    /// `tool_result` block names, whatever the line's `parent_tool_use_id`.
    fn observe_content(&mut self, event: &serde_json::Value, at: Duration) {
        let Some(blocks) = event
            .get("message")
            .and_then(|message| message.get("content"))
            .and_then(serde_json::Value::as_array)
        else {
            return;
        };
        for block in blocks {
            match block.get("type").and_then(serde_json::Value::as_str) {
                Some("tool_use") => self.open_call(block, at),
                Some("tool_result") => {
                    if let Some(id) = block.get("tool_use_id").and_then(serde_json::Value::as_str) {
                        self.close_call(cut(id), at);
                    }
                }
                _ => {}
            }
        }
    }

    /// Open the call a `tool_use` block starts, unless its id was seen before.
    /// A block without a string id is work that cannot be tracked: an unknown
    /// event.
    fn open_call(&mut self, block: &serde_json::Value, at: Duration) {
        let Some(id) = block.get("id").and_then(serde_json::Value::as_str).map(cut) else {
            self.unknown_event("unknown event tool_use", at);
            return;
        };
        if self.seen_calls.contains(id) {
            return;
        }
        if self.seen_calls.len() >= MAX_SEEN_IDS {
            self.overflowed(at);
            return;
        }
        if !self.has_room(at) {
            return;
        }
        self.seen_calls.insert(id.to_string());
        let input = block.get("input");
        let field = |name: &str| input.and_then(|input| input.get(name));
        let call = OpenCall {
            name: block
                .get("name")
                .and_then(serde_json::Value::as_str)
                .map(|name| cut(name).to_string()),
            timeout_ms: field("timeout").and_then(serde_json::Value::as_u64),
            run_in_background: field("run_in_background").and_then(serde_json::Value::as_bool),
            opened_at: at,
            seq: self.take_seq(),
        };
        self.calls.insert(id.to_string(), call);
    }

    /// Close the call or attached partway item `id` names. A result for a call
    /// never opened changes no open item (D-04) and extends the silence after
    /// its line (D-07).
    fn close_call(&mut self, id: &str, at: Duration) {
        self.calls.remove(id);
        let was_attached = self.attached.remove(id).is_some();
        if !was_attached && !self.seen_calls.contains(id) {
            self.set_transient("attached partway", Some(id), at);
        }
    }

    /// Fold a `system` line: tasks, the background list, retries and
    /// compaction. Every other known subtype changes no budget.
    fn observe_system(&mut self, event: &serde_json::Value, at: Duration) {
        match event.get("subtype").and_then(serde_json::Value::as_str) {
            Some("task_started" | "task_progress") => self.touch_task(event, at),
            Some("task_notification" | "task_updated") => self.update_task(event, at),
            Some("background_tasks_changed") => self.observe_background(event.get("tasks"), at),
            Some("api_retry") => {
                let delay_ms = event
                    .get("retry_delay_ms")
                    .and_then(serde_json::Value::as_u64);
                let opened = self.open(at);
                self.retry = Some(PendingRetry { delay_ms, opened });
            }
            Some("status") => {
                let compacting =
                    event.get("status").and_then(serde_json::Value::as_str) == Some("compacting");
                if !compacting {
                    self.compaction = None;
                } else if self.compaction.is_none() {
                    self.compaction = Some(self.open(at));
                }
            }
            Some("compact_boundary") => self.compaction = None,
            _ => {}
        }
    }

    /// Open the task a line names, or keep the first `task_type` and
    /// `tool_use_id` of one already open (Pitfall 4).
    fn touch_task(&mut self, event: &serde_json::Value, at: Duration) {
        let text = |name: &str| {
            event
                .get(name)
                .and_then(serde_json::Value::as_str)
                .map(|text| cut(text).to_string())
        };
        let Some(task_id) = text("task_id") else {
            return;
        };
        let (task_type, tool_use_id) = (text("task_type"), text("tool_use_id"));
        if let Some(task) = self.tasks.get_mut(&task_id) {
            task.task_type = task.task_type.take().or(task_type);
            task.tool_use_id = task.tool_use_id.take().or(tool_use_id);
            return;
        }
        if !self.has_room(at) {
            return;
        }
        let task = OpenTask {
            task_type,
            tool_use_id,
            opened_at: at,
            seq: self.take_seq(),
        };
        self.tasks.insert(task_id, task);
    }

    /// A terminal status ends the task and its background entry; any other
    /// status, or none, keeps it open, opening it untyped when unseen
    /// (review #6). A terminal status for an unseen id changes nothing (D-04).
    fn update_task(&mut self, event: &serde_json::Value, at: Duration) {
        let Some(task_id) = event
            .get("task_id")
            .and_then(serde_json::Value::as_str)
            .map(cut)
        else {
            return;
        };
        let terminal = [Some(event), event.get("patch")]
            .into_iter()
            .filter_map(|value| value?.get("status")?.as_str())
            .any(|status| super::TERMINAL_TASK_STATUSES.contains(&status));
        if terminal {
            self.tasks.remove(task_id);
            self.background.remove(task_id);
            return;
        }
        self.touch_task(event, at);
    }

    /// Apply one `background_tasks_changed` snapshot (see [`Self::background`]).
    fn observe_background(&mut self, tasks: Option<&serde_json::Value>, at: Duration) {
        let Some(entries) = tasks.and_then(serde_json::Value::as_array) else {
            if self.background_unreadable.is_none() {
                self.background_unreadable = Some(self.open(at));
            }
            return;
        };
        self.background_unreadable = None;
        let room = MAX_TRACKED_ITEMS
            .saturating_sub(self.calls.len() + self.tasks.len() + self.attached.len());
        let mut listed: HashMap<String, BackgroundEntry> = HashMap::new();
        let mut idless = false;
        for entry in entries {
            let Some(task_id) = entry
                .get("task_id")
                .and_then(serde_json::Value::as_str)
                .map(cut)
            else {
                idless = true;
                continue;
            };
            let task_type = entry
                .get("task_type")
                .and_then(serde_json::Value::as_str)
                .map(|task_type| cut(task_type).to_string());
            let kept = self
                .background
                .remove(task_id)
                .or_else(|| listed.remove(task_id));
            let mut kept = match kept {
                Some(kept) => kept,
                None if listed.len() >= room => {
                    self.overflowed(at);
                    continue;
                }
                None => BackgroundEntry {
                    task_type: None,
                    opened: self.open(at),
                },
            };
            kept.task_type = kept.task_type.or(task_type);
            listed.insert(task_id.to_string(), kept);
        }
        self.background = listed;
        self.background_idless = match (idless, self.background_idless) {
            (false, _) => None,
            (true, Some(kept)) => Some(kept),
            (true, None) => Some(self.open(at)),
        };
    }

    /// Every open item with its class and raw limit.
    fn candidates(&self, budgets: &IdleBudgets) -> Vec<Candidate> {
        let extended = |label: String, id: Option<&String>, opened: Opened| {
            let item = OpenItem {
                label,
                id: id.cloned(),
                opened_at: opened.at,
            };
            (BudgetClass::Extended, budgets.extended, item, opened.seq)
        };
        let mut found: Vec<Candidate> = Vec::new();
        for (id, call) in &self.calls {
            let (class, raw) = call_class(call, budgets);
            let item = OpenItem {
                label: call.name.as_deref().unwrap_or("unknown tool").to_string(),
                id: Some(id.clone()),
                opened_at: call.opened_at,
            };
            found.push((class, raw, item, call.seq));
        }
        for (id, task) in &self.tasks {
            if !self.covered_by_bash_call(task) {
                let opened = Opened {
                    at: task.opened_at,
                    seq: task.seq,
                };
                found.push(extended(
                    task_label(task.task_type.as_deref()),
                    Some(id),
                    opened,
                ));
            }
        }
        for (id, opened) in &self.attached {
            found.push(extended("attached partway".to_string(), Some(id), *opened));
        }
        for (id, entry) in &self.background {
            if !self.tasks.contains_key(id) {
                let label = task_label(entry.task_type.as_deref());
                found.push(extended(label, Some(id), entry.opened));
            }
        }
        let singles = [
            ("task untyped", self.background_idless),
            ("background tasks unreadable", self.background_unreadable),
            ("compaction", self.compaction),
        ];
        for (label, opened) in singles {
            if let Some(opened) = opened {
                found.push(extended(label.to_string(), None, opened));
            }
        }
        if let Some(opened) = self.overflow {
            // Once the tracker has lost count, no item it still holds explains
            // the budget, so the overflow wins every tie.
            let at_last = Opened {
                seq: u64::MAX,
                ..opened
            };
            found.push(extended("untracked items".to_string(), None, at_last));
        }
        if let Some(retry) = self.retry {
            let mut candidate = extended("api_retry".to_string(), None, retry.opened);
            if let Some(delay_ms) = retry.delay_ms {
                candidate.0 = BudgetClass::Bounded;
                candidate.1 = Duration::from_millis(delay_ms).saturating_add(budgets.retry_margin);
            }
            found.push(candidate);
        }
        if let Some(transient) = &self.transient {
            let Transient { item, seq } = transient.clone();
            found.push((BudgetClass::Extended, budgets.extended, item, seq));
        }
        found
    }

    /// The budget in force: the open item with the largest limit, ties going
    /// to the item opened latest, or the short budget with nothing open.
    ///
    /// A raw limit taken from an agent-declared value is capped at
    /// `budgets.extended` (review #1); every limit is then raised to
    /// `budgets.short`, so no open work gets less time than no work (D-09).
    pub(crate) fn budget_in_force(&self, budgets: &IdleBudgets) -> Budget {
        self.candidates(budgets)
            .into_iter()
            .map(|(class, raw, item, seq)| {
                let limit = raw.min(budgets.extended).max(budgets.short);
                (limit, seq, class, item)
            })
            .max_by_key(|(limit, seq, ..)| (*limit, *seq))
            .map_or_else(
                || Budget::short(budgets),
                |(limit, _, class, item)| Budget {
                    class,
                    limit,
                    item: Some(item),
                },
            )
    }

    /// Whether `task` is the `local_bash` task of an open foreground Bash
    /// call, whose own bounded class covers it (Pitfall 2). Decided from the
    /// call's state now, so the call's `tool_result` turns a task still open
    /// extended without a further event (Pitfall 3).
    fn covered_by_bash_call(&self, task: &OpenTask) -> bool {
        if task.task_type.as_deref() != Some("local_bash") {
            return false;
        }
        task.tool_use_id
            .as_ref()
            .and_then(|id| self.calls.get(id))
            .is_some_and(|call| {
                call.name.as_deref() == Some("Bash") && call.run_in_background != Some(true)
            })
    }
}

/// The label of an event outside the known set, or `None` for a known one:
/// `unknown event {type}`, `unknown event system/{subtype}` (`?` for a
/// missing subtype), or `unknown event` when `type` is not a string.
fn unknown_event_label(event: &serde_json::Value) -> Option<String> {
    let Some(event_type) = event.get("type").and_then(serde_json::Value::as_str) else {
        return Some("unknown event".to_string());
    };
    if !KNOWN_EVENT_TYPES.contains(&event_type) {
        return Some(format!("unknown event {event_type}"));
    }
    if event_type != "system" {
        return None;
    }
    match event.get("subtype").and_then(serde_json::Value::as_str) {
        Some(subtype) if KNOWN_SYSTEM_SUBTYPES.contains(&subtype) => None,
        Some(subtype) => Some(format!("unknown event system/{subtype}")),
        None => Some("unknown event system/?".to_string()),
    }
}

/// `text` cut to its first [`MAX_STORED_CHARS`] characters, so an id or name
/// the agent writes takes bounded memory and every lookup cuts the same way.
fn cut(text: &str) -> &str {
    text.char_indices()
        .nth(MAX_STORED_CHARS)
        .map_or(text, |(end, _)| &text[..end])
}

/// `task {task_type}`, or `task untyped` when no type is known.
fn task_label(task_type: Option<&str>) -> String {
    format!("task {}", task_type.unwrap_or("untyped"))
}

/// Whether a call to `name` is short: a [`SHORT_TOOLS`] name, or an MCP call
/// whose tool is [`DEVFLOW_ASK_TOOL`].
fn is_short_tool(name: &str) -> bool {
    SHORT_TOOLS.contains(&name)
        || (name.starts_with("mcp__") && name.rsplit("__").next() == Some(DEVFLOW_ASK_TOOL))
}

/// A call's class and raw limit (D-05, D-07): a short tool takes the short
/// budget; a foreground Bash call is bounded by its declared `timeout` (or the
/// default) plus the margin; a background Bash, an unnamed call and every
/// other tool are extended.
fn call_class(call: &OpenCall, budgets: &IdleBudgets) -> (BudgetClass, Duration) {
    let Some(name) = call.name.as_deref() else {
        return (BudgetClass::Extended, budgets.extended);
    };
    if is_short_tool(name) {
        return (BudgetClass::Short, budgets.short);
    }
    if name != "Bash" || call.run_in_background == Some(true) {
        return (BudgetClass::Extended, budgets.extended);
    }
    let declared = call
        .timeout_ms
        .map_or(budgets.bash_default, Duration::from_millis);
    (
        BudgetClass::Bounded,
        declared.saturating_add(budgets.bash_margin),
    )
}

#[cfg(test)]
mod replay;

#[cfg(test)]
mod tests {
    use super::*;

    const SUBAGENT_TASK_ID: &str = "a5c0bae42941134b0";

    fn task_started(task_id: &str, task_type: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "system",
            "subtype": "task_started",
            "task_id": task_id,
            "tool_use_id": "toolu_017H7RUmWejPcfm5Dc1whhdi",
            "task_type": task_type,
        })
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn an_open_subagent_task_is_killed_at_the_extended_budget() {
        let mut tracker = IdleTracker::default();
        tracker.observe(&task_started(SUBAGENT_TASK_ID, "local_agent"), secs(5));
        let budget = tracker.budget_in_force(&IdleBudgets::new(secs(120)));
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(budget.limit, secs(1800), "{budget:?}");
        let Wake::Kill(kill) = judge_wake(&budget, None, secs(1800), secs(1805)) else {
            panic!("a silence of the extended budget with a task open was not killed");
        };
        assert_eq!(
            kill.text(),
            "extended budget 1800s, silent 1800s, open: task local_agent a5c0bae42941134b0, \
             age 1800s"
        );
    }

    fn slow_mcp_budget() -> Budget {
        Budget {
            class: BudgetClass::Extended,
            limit: secs(1800),
            item: Some(OpenItem {
                label: "mcp__slow__slow_op".to_string(),
                id: Some("toolu_slow".to_string()),
                opened_at: secs(10),
            }),
        }
    }

    #[test]
    fn after_the_close_rule_the_wait_is_the_short_budget_even_with_an_open_call() {
        let wait = next_wait(&slow_mcp_budget(), &IdleBudgets::new(secs(120)), true);
        assert_eq!(wait, secs(120));
    }

    #[test]
    fn before_the_close_rule_the_wait_is_the_budget_in_force() {
        let wait = next_wait(&slow_mcp_budget(), &IdleBudgets::new(secs(120)), false);
        assert_eq!(wait, secs(1800));
    }
    fn assistant_tool_use(id: &str, name: &str, input: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "type": "assistant",
            "message": {
                "content": [{"type": "tool_use", "id": id, "name": name, "input": input}],
            },
        })
    }

    fn short_budget(limit: Duration) -> Budget {
        Budget {
            class: BudgetClass::Short,
            limit,
            item: None,
        }
    }

    #[test]
    fn a_silence_exactly_at_its_budget_is_killed() {
        let wake = judge_wake(&short_budget(secs(120)), None, secs(120), secs(130));
        assert!(matches!(wake, Wake::Kill(_)), "{wake:?}");
    }

    #[test]
    fn a_silence_one_millisecond_short_of_its_budget_waits() {
        let wake = judge_wake(
            &short_budget(secs(120)),
            None,
            Duration::from_millis(119_999),
            secs(130),
        );
        assert_eq!(wake, Wake::Wait(Duration::from_millis(1)));
    }

    #[test]
    fn two_open_items_with_one_budget_name_the_latest_opened() {
        let mut tracker = IdleTracker::default();
        tracker.observe(
            &assistant_tool_use("toolu_agent", "Agent", serde_json::json!({})),
            secs(1),
        );
        tracker.observe(&task_started(SUBAGENT_TASK_ID, "local_agent"), secs(2));
        let budget = tracker.budget_in_force(&IdleBudgets::new(secs(120)));
        let Wake::Kill(kill) = judge_wake(&budget, None, secs(1800), secs(1802)) else {
            panic!("a silence of the extended budget was not killed: {budget:?}");
        };
        assert_eq!(
            kill.text(),
            "extended budget 1800s, silent 1800s, open: task local_agent a5c0bae42941134b0, \
             age 1800s"
        );
    }

    #[test]
    fn a_bounded_budget_below_the_short_budget_is_raised_to_it() {
        let mut tracker = IdleTracker::default();
        tracker.observe(
            &assistant_tool_use("c-1", "Bash", serde_json::json!({"timeout": 10_000})),
            secs(0),
        );
        let budget = tracker.budget_in_force(&IdleBudgets::new(secs(120)));
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, secs(120), "{budget:?}");
    }

    #[test]
    fn a_huge_declared_bash_timeout_is_capped_at_the_extended_budget() {
        let mut tracker = IdleTracker::default();
        tracker.observe(
            &assistant_tool_use("c-1", "Bash", serde_json::json!({"timeout": u64::MAX})),
            secs(0),
        );
        let budget = tracker.budget_in_force(&IdleBudgets::new(secs(120)));
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, secs(1800), "{budget:?}");
        let Wake::Kill(kill) = judge_wake(&budget, None, secs(1800), secs(1800)) else {
            panic!("a declared timeout of u64::MAX was not capped: {budget:?}");
        };
        assert_eq!(
            kill.text(),
            "bounded budget 1800s, silent 1800s, open: Bash c-1, age 1800s"
        );
    }

    #[test]
    fn a_short_budget_above_the_ceiling_lifts_every_class_to_it() {
        let mut tracker = IdleTracker::default();
        tracker.observe(&task_started(SUBAGENT_TASK_ID, "local_agent"), secs(0));
        let budget = tracker.budget_in_force(&IdleBudgets::new(secs(3600)));
        assert_eq!(budget.limit, secs(3600), "{budget:?}");
    }

    const QUESTION_BOUND: Duration = Duration::from_secs(960);

    #[test]
    fn an_open_question_gate_holds_a_silence_past_the_short_budget() {
        let wake = judge_wake(
            &short_budget(secs(120)),
            Some(("g-1", QUESTION_BOUND)),
            secs(500),
            secs(505),
        );
        assert_eq!(wake, Wake::Wait(secs(120)));
    }

    #[test]
    fn a_silence_past_the_question_bound_is_killed_naming_the_gate() {
        let wake = judge_wake(
            &short_budget(secs(120)),
            Some(("g-1", QUESTION_BOUND)),
            secs(960),
            secs(965),
        );
        let Wake::Kill(kill) = wake else {
            panic!("a silence of the question bound was not killed: {wake:?}");
        };
        assert_eq!(
            kill.text(),
            "question hold budget 960s, silent 960s, open: question gate g-1, age 960s"
        );
    }

    fn extended_task_budget() -> Budget {
        let mut tracker = IdleTracker::default();
        tracker.observe(&task_started(SUBAGENT_TASK_ID, "local_agent"), secs(5));
        tracker.budget_in_force(&IdleBudgets::new(secs(120)))
    }

    #[test]
    fn an_extended_budget_outranks_the_question_bound() {
        let wake = judge_wake(
            &extended_task_budget(),
            Some(("g-1", QUESTION_BOUND)),
            secs(1000),
            secs(1005),
        );
        assert_eq!(wake, Wake::Wait(secs(800)));
    }

    #[test]
    fn an_extended_budget_with_a_question_gate_open_is_killed_as_extended() {
        let wake = judge_wake(
            &extended_task_budget(),
            Some(("g-1", QUESTION_BOUND)),
            secs(1800),
            secs(1805),
        );
        let Wake::Kill(kill) = wake else {
            panic!("a silence of the extended budget was not killed: {wake:?}");
        };
        assert_eq!(
            kill.text(),
            "extended budget 1800s, silent 1800s, open: task local_agent a5c0bae42941134b0, \
             age 1800s"
        );
    }

    /// Today's loop wakes at the window, holds one more full window while the
    /// gate is open inside its bound, and kills at the next wake (review #5).
    #[test]
    fn an_antigravity_question_hold_keeps_todays_wake_arithmetic() {
        let window = Budget {
            class: BudgetClass::SingleWindow,
            limit: secs(900),
            item: None,
        };
        let hold = Some(("g-1", QUESTION_BOUND));
        assert_eq!(
            judge_wake(&window, hold, secs(900), secs(905)),
            Wake::Wait(secs(900))
        );
        let wake = judge_wake(&window, hold, secs(1800), secs(1805));
        let Wake::Kill(kill) = wake else {
            panic!("a silence of two windows with the gate open was not killed: {wake:?}");
        };
        assert_eq!(
            kill.text(),
            "single window budget 900s, silent 1800s, open: question gate g-1, age 1800s"
        );
    }

    /// A window longer than the question bound (the capture shape's 1800 s)
    /// runs its full length while a question is open, and the kill at its end
    /// names the open gate (#378).
    #[test]
    fn a_single_window_longer_than_its_question_bound_is_not_cut_by_an_open_question() {
        let window = Budget {
            class: BudgetClass::SingleWindow,
            limit: secs(1800),
            item: None,
        };
        let hold = Some(("g-1", QUESTION_BOUND));
        assert_eq!(
            judge_wake(&window, hold, secs(1000), secs(1005)),
            Wake::Wait(secs(800)),
            "an open question cut a window longer than its bound"
        );
        let wake = judge_wake(&window, hold, secs(1800), secs(1805));
        let Wake::Kill(kill) = wake else {
            panic!("a silence of the full window with the gate open was not killed: {wake:?}");
        };
        assert_eq!(
            kill.text(),
            "single window budget 1800s, silent 1800s, open: question gate g-1, age 1800s"
        );
    }

    #[test]
    fn a_kill_text_bounds_an_agent_supplied_tool_name() {
        let name = format!("{}\u{1b}{}", "x".repeat(10), "x".repeat(189));
        let item = OpenItem {
            label: name,
            id: Some("toolu_1".to_string()),
            opened_at: secs(0),
        };
        let text = item.describe(secs(5));
        let label: String = text.chars().take(MAX_TEXT_FIELD_CHARS).collect();
        assert!(label.ends_with('…'), "label: {label}");
        assert!(!label.chars().any(char::is_control), "label: {label:?}");
        assert_eq!(
            text.chars().skip(MAX_TEXT_FIELD_CHARS).collect::<String>(),
            " toolu_1, age 5s",
            "text: {text}"
        );
    }

    // The event helpers below build the shapes RESEARCH printed from the
    // trial streams, with short synthetic ids (`c-1`, `b1`) in place of the
    // CLI's `toolu_…` and hex task ids: the tracker treats every id as opaque.

    fn budgets() -> IdleBudgets {
        IdleBudgets::new(secs(120))
    }

    fn millis(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A `tool_use` line from inside the subagent whose call is `parent`.
    fn subagent_tool_use(
        parent: &str,
        id: &str,
        name: &str,
        input: serde_json::Value,
    ) -> serde_json::Value {
        let mut line = assistant_tool_use(id, name, input);
        line["parent_tool_use_id"] = serde_json::json!(parent);
        line
    }

    fn tool_result(id: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "user",
            "message": {"content": [{"type": "tool_result", "tool_use_id": id}]},
        })
    }

    fn subagent_tool_result(parent: &str, id: &str) -> serde_json::Value {
        let mut line = tool_result(id);
        line["parent_tool_use_id"] = serde_json::json!(parent);
        line
    }

    fn task_started_by(task_id: &str, task_type: &str, tool_use_id: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "system",
            "subtype": "task_started",
            "task_id": task_id,
            "tool_use_id": tool_use_id,
            "task_type": task_type,
        })
    }

    fn task_progress(task_id: &str) -> serde_json::Value {
        serde_json::json!({"type": "system", "subtype": "task_progress", "task_id": task_id})
    }

    fn task_notification(task_id: &str, status: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "system",
            "subtype": "task_notification",
            "task_id": task_id,
            "status": status,
        })
    }

    /// The budget in force after `events`, each `(offset, line)`.
    fn budget_after(events: &[(Duration, serde_json::Value)]) -> Budget {
        let mut tracker = IdleTracker::default();
        for (at, event) in events {
            tracker.observe(event, *at);
        }
        tracker.budget_in_force(&budgets())
    }

    /// The kill text after a silence of the extended budget that began when
    /// the stream was at `last`.
    fn extended_kill_text(budget: &Budget, last: Duration) -> String {
        let silence = EXTENDED_BUDGET;
        let Wake::Kill(kill) = judge_wake(budget, None, silence, last + silence) else {
            panic!("a silence of the extended budget was not killed: {budget:?}");
        };
        kill.text()
    }

    fn label_of(budget: &Budget) -> Option<&str> {
        budget.item.as_ref().map(|item| item.label.as_str())
    }

    fn bash(timeout_ms: u64) -> serde_json::Value {
        serde_json::json!({"command": "cargo test", "timeout": timeout_ms})
    }

    #[test]
    fn a_foreground_bash_is_bounded_by_its_declared_timeout() {
        let budget = budget_after(&[
            (
                millis(8_700),
                assistant_tool_use("c-1", "Bash", bash(300_000)),
            ),
            (millis(14_700), task_started_by("b1", "local_bash", "c-1")),
        ]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, secs(360), "{budget:?}");
        let item = budget.item.as_ref().expect("the Bash call is the item");
        assert_eq!(
            (item.label.as_str(), item.id.as_deref()),
            ("Bash", Some("c-1"))
        );
    }

    #[test]
    fn a_foreground_bash_without_a_timeout_is_bounded_at_three_minutes() {
        let input = serde_json::json!({"command": "ls"});
        let budget = budget_after(&[(secs(0), assistant_tool_use("c-1", "Bash", input))]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, secs(180), "{budget:?}");
    }

    #[test]
    fn a_bash_timeout_of_another_json_type_reads_as_no_timeout() {
        let input = serde_json::json!({"command": "ls", "timeout": "300000"});
        let budget = budget_after(&[(secs(0), assistant_tool_use("c-1", "Bash", input))]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, secs(180), "{budget:?}");
    }

    #[test]
    fn a_background_bash_is_extended() {
        let input = serde_json::json!({"command": "sleep 600", "run_in_background": true});
        let budget = budget_after(&[(secs(0), assistant_tool_use("c-1", "Bash", input))]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("Bash"), "{budget:?}");
    }

    #[test]
    fn a_local_bash_task_outliving_its_call_is_extended() {
        let budget = budget_after(&[
            (secs(1), assistant_tool_use("c-1", "Bash", bash(300_000))),
            (secs(2), task_started_by("b1", "local_bash", "c-1")),
            (secs(3), tool_result("c-1")),
        ]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("task local_bash"), "{budget:?}");
    }

    #[test]
    fn an_open_subagent_outranks_its_bounded_call() {
        let budget = budget_after(&[
            (
                secs(1),
                assistant_tool_use("a-1", "Agent", serde_json::json!({})),
            ),
            (secs(2), task_started_by("s1", "local_agent", "a-1")),
            (
                secs(3),
                subagent_tool_use("a-1", "c-1", "Bash", bash(300_000)),
            ),
            (secs(4), task_started_by("b1", "local_bash", "c-1")),
        ]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("task local_agent"), "{budget:?}");
    }

    #[test]
    fn a_subagent_call_is_open_until_its_tool_result() {
        let mut tracker = IdleTracker::default();
        tracker.observe(
            &assistant_tool_use("a-1", "Agent", serde_json::json!({})),
            secs(1),
        );
        tracker.observe(
            &subagent_tool_use("a-1", "w-1", "WebFetch", serde_json::json!({})),
            secs(2),
        );
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("WebFetch"), "{budget:?}");
        tracker.observe(&subagent_tool_result("a-1", "w-1"), secs(3));
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("Agent"), "{budget:?}");
    }

    #[test]
    fn a_tool_progress_heartbeat_opens_no_call() {
        let budget = budget_after(&[
            (secs(1), assistant_tool_use("c-1", "Bash", bash(300_000))),
            (
                secs(2),
                serde_json::json!({
                    "type": "tool_progress",
                    "tool_use_id": "c-1-heartbeat-0",
                    "parent_tool_use_id": "c-1",
                    "tool_name": "Bash",
                }),
            ),
            (secs(3), tool_result("c-1")),
        ]);
        assert_eq!(budget, Budget::short(&budgets()));
    }

    #[test]
    fn an_end_for_an_unseen_id_changes_no_open_item() {
        let budget = budget_after(&[
            (
                secs(1),
                assistant_tool_use("r-1", "Read", serde_json::json!({})),
            ),
            (secs(2), tool_result("u-1")),
            (secs(3), task_notification("t-9", "completed")),
        ]);
        assert_eq!(budget.class, BudgetClass::Short, "{budget:?}");
        assert_eq!(label_of(&budget), Some("Read"), "{budget:?}");
    }

    #[test]
    fn task_progress_keeps_the_type_its_task_started_with() {
        let budget = budget_after(&[
            (secs(1), assistant_tool_use("c-1", "Bash", bash(300_000))),
            (secs(2), task_started_by("b1", "local_bash", "c-1")),
            (secs(3), task_progress("b1")),
        ]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(label_of(&budget), Some("Bash"), "{budget:?}");
    }

    #[test]
    fn a_task_first_seen_in_progress_is_extended() {
        let budget = budget_after(&[(secs(1), task_progress("t-1"))]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("task untyped"), "{budget:?}");
    }

    #[test]
    fn known_short_tools_are_short_inside_a_subagent_line() {
        let budget = budget_after(&[
            (
                secs(1),
                assistant_tool_use("a-1", "Agent", serde_json::json!({})),
            ),
            (
                secs(2),
                subagent_tool_use("a-1", "r-1", "Read", serde_json::json!({})),
            ),
            (secs(3), tool_result("a-1")),
        ]);
        assert_eq!(budget.class, BudgetClass::Short, "{budget:?}");
        assert_eq!(label_of(&budget), Some("Read"), "{budget:?}");
    }

    fn class_of_tool(name: &str) -> BudgetClass {
        let call = assistant_tool_use("c-1", name, serde_json::json!({}));
        budget_after(&[(secs(0), call)]).class
    }

    #[test]
    fn the_devflow_ask_call_is_short() {
        assert_eq!(
            class_of_tool("mcp__devflow__devflow_ask"),
            BudgetClass::Short
        );
    }

    #[test]
    fn another_mcp_call_is_extended() {
        assert_eq!(class_of_tool("mcp__slow__slow_op"), BudgetClass::Extended);
    }

    #[test]
    fn web_search_is_extended() {
        assert_eq!(class_of_tool("WebSearch"), BudgetClass::Extended);
    }

    #[test]
    fn an_unknown_tool_name_is_extended() {
        assert_eq!(class_of_tool("TodoWrite"), BudgetClass::Extended);
    }

    #[test]
    fn a_tool_use_without_a_name_is_an_unknown_tool() {
        let line = serde_json::json!({
            "type": "assistant",
            "message": {"content": [{"type": "tool_use", "id": "c-2", "input": {}}]},
        });
        let budget = budget_after(&[(secs(0), line)]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(
            extended_kill_text(&budget, secs(0)),
            "extended budget 1800s, silent 1800s, open: unknown tool c-2, age 1800s"
        );
    }

    fn background_tasks(tasks: serde_json::Value) -> serde_json::Value {
        serde_json::json!({
            "type": "system",
            "subtype": "background_tasks_changed",
            "tasks": tasks,
        })
    }

    fn listed_agent(task_id: &str) -> serde_json::Value {
        background_tasks(serde_json::json!([{"task_id": task_id, "task_type": "local_agent"}]))
    }

    fn assistant_text() -> serde_json::Value {
        serde_json::json!({
            "type": "assistant",
            "message": {"content": [{"type": "text", "text": "working"}]},
        })
    }

    fn tool_progress(parent: &str) -> serde_json::Value {
        serde_json::json!({
            "type": "tool_progress",
            "tool_use_id": format!("{parent}-heartbeat-0"),
            "parent_tool_use_id": parent,
            "tool_name": "Bash",
        })
    }

    #[test]
    fn background_tasks_changed_lists_extended_work_until_a_later_list_drops_it() {
        let mut tracker = IdleTracker::default();
        tracker.observe(&listed_agent("b1"), secs(1));
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(
            extended_kill_text(&budget, secs(1)),
            "extended budget 1800s, silent 1800s, open: task local_agent b1, age 1800s"
        );
        tracker.observe(&background_tasks(serde_json::json!([])), secs(2));
        assert_eq!(
            tracker.budget_in_force(&budgets()),
            Budget::short(&budgets())
        );
    }

    #[test]
    fn a_relisted_background_task_keeps_its_open_time() {
        let budget = budget_after(&[
            (secs(1), listed_agent("b1")),
            (secs(50), listed_agent("b1")),
        ]);
        assert_eq!(
            extended_kill_text(&budget, secs(50)),
            "extended budget 1800s, silent 1800s, open: task local_agent b1, age 1849s"
        );
    }

    #[test]
    fn a_terminal_task_event_removes_a_listed_background_task() {
        let budget = budget_after(&[
            (secs(1), listed_agent("b1")),
            (secs(2), task_notification("b1", "completed")),
        ]);
        assert_eq!(budget, Budget::short(&budgets()));
    }

    #[test]
    fn a_listed_task_that_is_also_tracked_follows_its_own_rule() {
        let listed =
            background_tasks(serde_json::json!([{"task_id": "b1", "task_type": "local_bash"}]));
        let budget = budget_after(&[
            (secs(1), assistant_tool_use("c-1", "Bash", bash(300_000))),
            (secs(2), listed),
            (secs(3), task_started_by("b1", "local_bash", "c-1")),
        ]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, secs(360), "{budget:?}");
        assert_eq!(label_of(&budget), Some("Bash"), "{budget:?}");
    }

    #[test]
    fn a_background_entry_without_an_id_is_extended_untyped() {
        let budget = budget_after(&[(secs(0), background_tasks(serde_json::json!([{}])))]);
        assert_eq!(
            extended_kill_text(&budget, secs(0)),
            "extended budget 1800s, silent 1800s, open: task untyped, age 1800s"
        );
    }

    #[test]
    fn an_unreadable_background_list_is_extended() {
        let mut tracker = IdleTracker::default();
        tracker.observe(&background_tasks(serde_json::json!("x")), secs(0));
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(
            extended_kill_text(&budget, secs(0)),
            "extended budget 1800s, silent 1800s, open: background tasks unreadable, age 1800s"
        );
        tracker.observe(&background_tasks(serde_json::json!([])), secs(1));
        assert_eq!(
            tracker.budget_in_force(&budgets()),
            Budget::short(&budgets())
        );
    }

    #[test]
    fn a_line_under_an_unseen_parent_opens_an_attached_partway_item() {
        let mut tracker = IdleTracker::default();
        let mut line = assistant_text();
        line["parent_tool_use_id"] = serde_json::json!("p-1");
        tracker.observe(&line, secs(0));
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(
            extended_kill_text(&budget, secs(0)),
            "extended budget 1800s, silent 1800s, open: attached partway p-1, age 1800s"
        );
        tracker.observe(&tool_result("p-1"), secs(1));
        assert_eq!(
            tracker.budget_in_force(&budgets()),
            Budget::short(&budgets())
        );
    }

    #[test]
    fn a_tool_progress_for_an_unseen_call_opens_an_attached_partway_item() {
        let budget = budget_after(&[(secs(0), tool_progress("c-9"))]);
        assert_eq!(
            extended_kill_text(&budget, secs(0)),
            "extended budget 1800s, silent 1800s, open: attached partway c-9, age 1800s"
        );
    }

    #[test]
    fn a_late_heartbeat_for_a_closed_call_opens_nothing() {
        let budget = budget_after(&[
            (secs(1), assistant_tool_use("c-1", "Bash", bash(300_000))),
            (secs(2), tool_result("c-1")),
            (secs(3), tool_progress("c-1")),
        ]);
        assert_eq!(budget, Budget::short(&budgets()));
    }

    #[test]
    fn a_tool_result_for_an_unseen_call_makes_the_next_silence_extended() {
        let mut tracker = IdleTracker::default();
        tracker.observe(&tool_result("u-1"), secs(0));
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(
            extended_kill_text(&budget, secs(0)),
            "extended budget 1800s, silent 1800s, open: attached partway u-1, age 1800s"
        );
        tracker.observe(&assistant_text(), secs(1));
        assert_eq!(
            tracker.budget_in_force(&budgets()),
            Budget::short(&budgets())
        );
    }

    #[test]
    fn a_non_terminal_update_for_an_unseen_task_opens_it_untyped() {
        let update = serde_json::json!({
            "type": "system",
            "subtype": "task_updated",
            "task_id": "t-9",
            "patch": {"status": "running"},
        });
        let budget = budget_after(&[(secs(0), update)]);
        assert_eq!(
            extended_kill_text(&budget, secs(0)),
            "extended budget 1800s, silent 1800s, open: task untyped t-9, age 1800s"
        );
    }

    fn system(subtype: &str, fields: serde_json::Value) -> serde_json::Value {
        let mut line = serde_json::json!({"type": "system", "subtype": subtype});
        if let (Some(line), Some(fields)) = (line.as_object_mut(), fields.as_object()) {
            line.extend(fields.clone());
        }
        line
    }

    fn api_retry(delay: serde_json::Value) -> serde_json::Value {
        system("api_retry", serde_json::json!({"retry_delay_ms": delay}))
    }

    fn status(status: serde_json::Value) -> serde_json::Value {
        system("status", serde_json::json!({"status": status}))
    }

    #[test]
    fn an_api_retry_is_bounded_by_its_delay_plus_two_minutes() {
        let budget = budget_after(&[(secs(0), api_retry(serde_json::json!(34_897)))]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, millis(154_897), "{budget:?}");
        assert_eq!(label_of(&budget), Some("api_retry"), "{budget:?}");
    }

    #[test]
    fn a_huge_retry_delay_is_capped_at_the_extended_budget() {
        let budget = budget_after(&[(secs(0), api_retry(serde_json::json!(u64::MAX)))]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(budget.limit, secs(1800), "{budget:?}");
        let Wake::Kill(kill) = judge_wake(&budget, None, secs(1800), secs(1800)) else {
            panic!("a retry delay of u64::MAX was not capped: {budget:?}");
        };
        assert_eq!(
            kill.text(),
            "bounded budget 1800s, silent 1800s, open: api_retry, age 1800s"
        );
    }

    #[test]
    fn the_next_assistant_line_clears_a_pending_retry() {
        let budget = budget_after(&[
            (secs(0), api_retry(serde_json::json!(34_897))),
            (secs(40), assistant_text()),
        ]);
        assert_eq!(budget, Budget::short(&budgets()));
    }

    #[test]
    fn an_api_retry_without_a_readable_delay_is_extended() {
        let budget = budget_after(&[(secs(0), system("api_retry", serde_json::json!({})))]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("api_retry"), "{budget:?}");
    }

    #[test]
    fn compaction_is_extended_until_its_boundary() {
        let mut tracker = IdleTracker::default();
        tracker.observe(&status(serde_json::json!("compacting")), secs(0));
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(label_of(&budget), Some("compaction"), "{budget:?}");
        tracker.observe(&system("compact_boundary", serde_json::json!({})), secs(30));
        assert_eq!(
            tracker.budget_in_force(&budgets()),
            Budget::short(&budgets())
        );
    }

    #[test]
    fn a_status_other_than_compacting_ends_compaction() {
        let budget = budget_after(&[
            (secs(0), status(serde_json::json!("compacting"))),
            (secs(30), status(serde_json::Value::Null)),
        ]);
        assert_eq!(budget, Budget::short(&budgets()));
    }

    #[test]
    fn an_unknown_event_type_makes_the_following_silence_extended() {
        let budget = budget_after(&[(secs(0), serde_json::json!({"type": "brand_new_event"}))]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(
            label_of(&budget),
            Some("unknown event brand_new_event"),
            "{budget:?}"
        );
    }

    #[test]
    fn the_next_known_line_ends_an_unknown_events_extension() {
        let budget = budget_after(&[
            (secs(0), serde_json::json!({"type": "brand_new_event"})),
            (secs(1), assistant_text()),
        ]);
        assert_eq!(budget, Budget::short(&budgets()));
    }

    #[test]
    fn an_unknown_system_subtype_is_an_unknown_event() {
        let budget = budget_after(&[(secs(0), system("brand_new", serde_json::json!({})))]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(
            label_of(&budget),
            Some("unknown event system/brand_new"),
            "{budget:?}"
        );
    }

    #[test]
    fn a_tool_use_without_an_id_is_an_unknown_event() {
        let line = serde_json::json!({
            "type": "assistant",
            "message": {"content": [{"type": "tool_use", "name": "Bash", "input": {}}]},
        });
        let budget = budget_after(&[(secs(0), line)]);
        assert_eq!(budget.class, BudgetClass::Extended, "{budget:?}");
        assert_eq!(
            label_of(&budget),
            Some("unknown event tool_use"),
            "{budget:?}"
        );
    }

    fn stream_event() -> serde_json::Value {
        serde_json::json!({
            "type": "stream_event",
            "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": "x"}},
        })
    }

    #[test]
    fn a_stream_event_after_a_bash_call_keeps_the_bash_as_the_item() {
        let budget = budget_after(&[
            (secs(0), assistant_tool_use("c-1", "Bash", bash(300_000))),
            (secs(1), stream_event()),
        ]);
        assert_eq!(budget.class, BudgetClass::Bounded, "{budget:?}");
        assert_eq!(label_of(&budget), Some("Bash"), "{budget:?}");
    }

    #[test]
    fn a_stream_event_with_nothing_open_stays_short() {
        let budget = budget_after(&[(secs(0), stream_event())]);
        assert_eq!(budget, Budget::short(&budgets()));
    }

    #[test]
    fn a_vcs_state_changed_line_changes_no_budget() {
        let line = system("vcs_state_changed", serde_json::json!({}));
        assert_eq!(budget_after(&[(secs(0), line)]), Budget::short(&budgets()));
    }

    #[test]
    fn a_permission_denied_line_changes_no_budget() {
        let line = system(
            "permission_denied",
            serde_json::json!({"tool_name": "Bash"}),
        );
        assert_eq!(budget_after(&[(secs(0), line)]), Budget::short(&budgets()));
    }

    #[test]
    fn a_commands_changed_line_changes_no_budget() {
        let line = system("commands_changed", serde_json::json!({}));
        assert_eq!(budget_after(&[(secs(0), line)]), Budget::short(&budgets()));
    }

    #[test]
    fn a_command_lifecycle_line_changes_no_budget() {
        let line = serde_json::json!({"type": "command_lifecycle", "state": "started"});
        assert_eq!(budget_after(&[(secs(0), line)]), Budget::short(&budgets()));
    }

    #[test]
    fn an_unknown_event_type_is_logged_once() {
        let mut tracker = IdleTracker::default();
        let line = serde_json::json!({"type": "brand_new_event"});
        tracker.observe(&line, secs(0));
        tracker.observe(&line, secs(1));
        assert_eq!(
            tracker.logged_unknown.len(),
            1,
            "{:?}",
            tracker.logged_unknown
        );
    }

    fn untracked_budget(tracker: &IdleTracker) {
        let budget = tracker.budget_in_force(&budgets());
        assert_eq!(budget.class, BudgetClass::Extended, "{:?}", budget.item);
        assert_eq!(label_of(&budget), Some("untracked items"), "{budget:?}");
    }

    #[test]
    fn a_tracker_past_its_item_cap_falls_to_the_extended_budget() {
        let mut tracker = IdleTracker::default();
        for n in 0..=MAX_TRACKED_ITEMS {
            let id = format!("r-{n}");
            tracker.observe(
                &assistant_tool_use(&id, "Read", serde_json::json!({})),
                secs(1),
            );
        }
        untracked_budget(&tracker);
    }

    #[test]
    fn a_tracker_past_its_seen_id_cap_falls_to_the_extended_budget() {
        let mut tracker = IdleTracker::default();
        for n in 0..=MAX_SEEN_IDS {
            let id = format!("r-{n}");
            tracker.observe(
                &assistant_tool_use(&id, "Read", serde_json::json!({})),
                secs(1),
            );
            tracker.observe(&tool_result(&id), secs(1));
        }
        untracked_budget(&tracker);
    }
}
