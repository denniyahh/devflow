"""scrub-idle-trial — builds the idle-replay fixtures of Phase 54.2 (plan 54.2-02, D-12, D-13, D-14).

The trial streams of #352 and the Phase 54 kill capture hold prompts, message text,
tool inputs and paths. This tool is the only path by which they enter the
repository: it keeps event structure and arrival offsets only (an allow-list), and
its check refuses any other key (``LEAK``) and any kept value outside its shape
(``BAD``), printing file and key path, never a value.

It also carries its own model of the per-class idle budgets (the class rules of
54.2-03-PLAN.md and the selection and judgement of 54.2-01-PLAN.md), so each
fixture header's expectations come from an implementation independent of the Rust
code Plan 05 replays.

SUBCOMMANDS
    build --trials DIR --capture PATH --out DIR [--short-secs S]
        Computes all fixtures in memory, judges every full stream at the short
        budget S (default 120), and writes nothing when any stream is killed: it
        prints ``KILLED <fixture> <kill text>; marker before the gap: <bool>`` per
        killed stream and ``LOWEST <n>``, the lowest whole-second short budget
        (never below 120) at which the whole corpus survives, and exits 1.
        Otherwise writes every fixture and prints
        ``wrote <N> fixtures at short <S>s; corpus survives from <n>s``.
    check DIR
        Checks the fixture directory: exactly the manifest's files, allow-listed
        keys with their value shapes, non-decreasing offsets, a well-formed header.
    selftest
        Runs the unittest cases below.

Safe to import: nothing runs at import time. Standard library only.
"""

from __future__ import annotations

import argparse
import io
import json
import math
import re
import sys
import tempfile
import unicodedata
import unittest
from collections.abc import Callable, Sequence
from dataclasses import dataclass, field
from datetime import datetime, timedelta
from pathlib import Path
from typing import Any, TextIO

MS_PER_SEC = 1000
DEFAULT_SHORT_SECS = 120
FLOOR_SHORT_SECS = 120
EXTENDED_MS = 1_800_000
BASH_MARGIN_MS = 60_000
BASH_DEFAULT_MS = 120_000
RETRY_MARGIN_MS = 120_000
U64_MAX = 2**64 - 1
LABEL_CHARS = 64

SHORT_TOOLS = frozenset(
    {"Read", "Edit", "Write", "Grep", "Glob", "Skill", "ToolSearch"}
)
TERMINAL_TASK_STATUSES = frozenset(
    {"completed", "killed", "failed", "stopped", "cancelled", "canceled", "error"}
)
KNOWN_TYPES = frozenset(
    {
        "assistant",
        "user",
        "result",
        "system",
        "rate_limit_event",
        "tool_progress",
        "stream_event",
        "command_lifecycle",
    }
)
KNOWN_SYSTEM_SUBTYPES = frozenset(
    {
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
    }
)

CAPTURE_SOURCE = "capture:phase-54"
DERIVED_NOTE = (
    "offsets derived from the assistant/user timestamps (an untimestamped line takes the "
    "previous offset, offsets never decrease); source line 1801, the task_notification "
    "stopped that the kill caused, is dropped"
)


@dataclass(frozen=True)
class ManifestEntry:
    """One fixture: its source kind and the source line numbers (1-based) it closes on and drops."""

    fixture: str
    kind: str
    closing_line: int
    drop_line: int | None = None


MANIFEST: tuple[ManifestEntry, ...] = (
    ManifestEntry("phase54_kill", "capture", 1802, 1801),
    ManifestEntry("t1_fg_bash_no_timeout", "trial", 36),
    ManifestEntry("t1b_fg_bash_declared", "trial", 33),
    ManifestEntry("t2_fg_subagent_bash", "trial", 36),
    ManifestEntry("t3_bg_subagent_bash", "trial", 33),
    ManifestEntry("t4_hook_sleep", "trial", 24),
    ManifestEntry("t9_slow_mcp", "trial", 33),
    ManifestEntry("t10_long_thinking", "trial", 22),
    ManifestEntry("t10b_long_thinking_opus", "trial", 71),
    ManifestEntry("t11a_compact_fill", "trial", 22),
    ManifestEntry("t11b_compact", "trial", 39),
    ManifestEntry("t12_overload", "trial", 30),
    ManifestEntry("t13_slow_webfetch", "trial", 37),
    ManifestEntry("t14_nested_subagent", "trial", 43),
    ManifestEntry("t15_main_long_write", "trial", 26),
    ManifestEntry("t16_sub_long_write", "trial", 30),
    ManifestEntry("t17_main_long_write_partial", "trial", 2713),
    ManifestEntry("t18_sub_async_long_write", "trial", 31),
    ManifestEntry("t19_sub_async_long_write_partial", "trial", 110),
)


@dataclass(frozen=True)
class Budget:
    """The budget in force: its class key, limit and the open item that set it."""

    cls: str
    limit_ms: int
    item: Item | None


@dataclass(frozen=True)
class Item:
    """An open item as the model selects it."""

    label: str
    item_id: str | None
    cls: str
    capped_raw_ms: int
    opened_at: int
    seq: int


@dataclass(frozen=True)
class Kill:
    """A kill: the budget in force, the kill offset and the silence (always the limit)."""

    budget: Budget
    at_ms: int

    def text(self) -> str:
        return kill_text(self.budget, self.budget.limit_ms, self.at_ms)


@dataclass(frozen=True)
class StreamJudgement:
    """A full stream's first kill (if any), the index of the line ending its gap, and the minimum surviving short budget."""

    kill: Kill | None
    kill_line: int | None
    min_surviving_short_ms: int


Event = tuple[int, "dict[str, Any] | None"]


# --- implementation -------------------------------------------------------- #


def bound_text(text: str, max_chars: int = LABEL_CHARS) -> str:
    """Every Cc character becomes a space; text over max_chars is cut to max_chars-1 plus an ellipsis."""
    clean = "".join(" " if unicodedata.category(ch) == "Cc" else ch for ch in text)
    if len(clean) <= max_chars:
        return clean
    return clean[: max(max_chars - 1, 0)] + "…"


TOP_LEVEL_KEPT = (
    "type",
    "subtype",
    "parent_tool_use_id",
    "tool_use_id",
    "task_id",
    "task_type",
    "status",
    "retry_delay_ms",
)


def _scrub_block(block: dict[str, Any]) -> dict[str, Any]:
    kept: dict[str, Any] = {}
    if "type" in block:
        kept["type"] = block["type"]
    if block.get("type") == "tool_use":
        for key in ("id", "name"):
            if key in block:
                kept[key] = block[key]
        source_input = block.get("input")
        if isinstance(source_input, dict):
            kept_input = {
                key: source_input[key]
                for key in ("timeout", "run_in_background")
                if key in source_input
            }
            if kept_input:
                kept["input"] = kept_input
    elif block.get("type") == "tool_result" and "tool_use_id" in block:
        kept["tool_use_id"] = block["tool_use_id"]
    return kept


def scrub_event(raw: Any) -> dict[str, Any]:
    """Keep only the allow-listed structure of one parsed stream event.

    A JSON value that is not an object scrubs to ``{}``: it has no top-level type,
    which is how the model and the tracker both read it.
    """
    if not isinstance(raw, dict):
        return {}
    if raw.get("type") == "stream_event":
        return {"type": "stream_event"}
    kept: dict[str, Any] = {key: raw[key] for key in TOP_LEVEL_KEPT if key in raw}
    patch = raw.get("patch")
    if isinstance(patch, dict) and "status" in patch:
        kept["patch"] = {"status": patch["status"]}
    tasks = raw.get("tasks")
    if isinstance(tasks, list):
        kept["tasks"] = [
            {key: entry[key] for key in ("task_id", "task_type") if key in entry}
            if isinstance(entry, dict)
            else {}
            for entry in tasks
        ]
    message = raw.get("message")
    if isinstance(message, dict) and isinstance(message.get("content"), list):
        kept["message"] = {
            "content": [
                _scrub_block(block)
                for block in message["content"]
                if isinstance(block, dict)
            ]
        }
    return kept


def _timestamp(raw_line: str) -> datetime | None:
    try:
        event = json.loads(raw_line)
    except ValueError:
        return None
    stamp = event.get("timestamp") if isinstance(event, dict) else None
    if not isinstance(stamp, str):
        return None
    try:
        return datetime.fromisoformat(stamp)
    except ValueError:
        return None


def derive_capture_offsets(raw_lines: Sequence[str]) -> list[int]:
    """Offsets (ms) from the first timestamped line; untimestamped lines take the previous offset; never decreasing."""
    first: datetime | None = None
    previous = 0
    offsets: list[int] = []
    for raw_line in raw_lines:
        stamp = _timestamp(raw_line)
        if stamp is not None:
            if first is None:
                first = stamp
            previous = max(previous, (stamp - first) // timedelta(milliseconds=1))
        offsets.append(previous)
    return offsets


def is_top_level_result_marker(raw: Any) -> bool:
    """A top-level ``result`` event whose ``result`` text holds a line starting DEVFLOW_RESULT."""
    if not isinstance(raw, dict) or raw.get("type") != "result":
        return False
    if raw.get("parent_tool_use_id") is not None:
        return False
    text = raw.get("result")
    if not isinstance(text, str):
        return False
    return any(
        line.strip().upper().startswith("DEVFLOW_RESULT") for line in text.splitlines()
    )


def _is_u64(value: Any) -> bool:
    return (
        isinstance(value, int) and not isinstance(value, bool) and 0 <= value <= U64_MAX
    )


def _str_or_none(value: Any) -> str | None:
    return value if isinstance(value, str) else None


@dataclass
class _Call:
    name: str | None
    background: bool
    timeout: Any
    opened_at: int
    seq: int


@dataclass
class _Task:
    task_type: str | None
    tool_use_id: str | None
    opened_at: int
    seq: int


@dataclass
class _Opened:
    opened_at: int
    seq: int
    task_type: str | None = None


@dataclass
class Tracker:
    """The model of the per-class idle budget tracker (54.2-03 class rules, 54.2-01 selection)."""

    seq: int = 0
    calls: dict[str, _Call] = field(default_factory=dict)
    seen_calls: set[str] = field(default_factory=set)
    tasks: dict[str, _Task] = field(default_factory=dict)
    attached: dict[str, _Opened] = field(default_factory=dict)
    transient: Item | None = None
    background: dict[str, _Opened] = field(default_factory=dict)
    background_idless: _Opened | None = None
    background_unreadable: _Opened | None = None
    retry: Item | None = None
    compaction: _Opened | None = None

    def _next(self, at_ms: int) -> _Opened:
        self.seq += 1
        return _Opened(at_ms, self.seq)

    def _transient(self, label: str, item_id: str | None, at_ms: int) -> None:
        opened = self._next(at_ms)
        self.transient = Item(
            label, item_id, "extended", EXTENDED_MS, at_ms, opened.seq
        )

    def observe(self, event: dict[str, Any] | None, at_ms: int) -> None:
        """Apply one event line; ``None`` is an unparseable line, which changes nothing."""
        if event is None:
            return
        parent = event.get("parent_tool_use_id")
        if (
            isinstance(parent, str)
            and parent not in self.seen_calls
            and parent not in self.attached
        ):
            self.attached[parent] = self._next(at_ms)
        etype = event.get("type")
        subtype = event.get("subtype")
        if not isinstance(etype, str) or etype not in KNOWN_TYPES:
            label = (
                f"unknown event {etype}" if isinstance(etype, str) else "unknown event"
            )
            self._transient(label, None, at_ms)
            return
        if etype == "system" and (
            not isinstance(subtype, str) or subtype not in KNOWN_SYSTEM_SUBTYPES
        ):
            shown = subtype if isinstance(subtype, str) else "?"
            self._transient(f"unknown event system/{shown}", None, at_ms)
            return
        self.transient = None
        if etype in ("assistant", "user", "result"):
            self.retry = None
        if etype in ("assistant", "user"):
            self._observe_blocks(event, at_ms)
        elif etype == "system":
            self._observe_system(event, subtype, at_ms)

    def _observe_blocks(self, event: dict[str, Any], at_ms: int) -> None:
        message = event.get("message")
        content = message.get("content") if isinstance(message, dict) else None
        if not isinstance(content, list):
            return
        for block in content:
            if not isinstance(block, dict):
                continue
            if block.get("type") == "tool_use":
                self._open_call(block, at_ms)
            elif block.get("type") == "tool_result":
                self._close_call(block.get("tool_use_id"), at_ms)

    def _open_call(self, block: dict[str, Any], at_ms: int) -> None:
        call_id = block.get("id")
        if not isinstance(call_id, str):
            self._transient("unknown event tool_use", None, at_ms)
            return
        if call_id in self.seen_calls:
            return
        self.seen_calls.add(call_id)
        source_input = block.get("input")
        source_input = source_input if isinstance(source_input, dict) else {}
        opened = self._next(at_ms)
        self.calls[call_id] = _Call(
            _str_or_none(block.get("name")),
            source_input.get("run_in_background") is True,
            source_input.get("timeout"),
            at_ms,
            opened.seq,
        )

    def _close_call(self, call_id: Any, at_ms: int) -> None:
        if not isinstance(call_id, str):
            return
        self.calls.pop(call_id, None)
        self.attached.pop(call_id, None)
        if call_id not in self.seen_calls:
            self._transient("attached partway", call_id, at_ms)

    def _observe_system(self, event: dict[str, Any], subtype: str, at_ms: int) -> None:
        if subtype in ("task_started", "task_progress"):
            self._touch_task(event, at_ms)
        elif subtype in ("task_notification", "task_updated"):
            self._update_task(event, at_ms)
        elif subtype == "background_tasks_changed":
            self._observe_background(event.get("tasks"), at_ms)
        elif subtype == "api_retry":
            self._observe_retry(event.get("retry_delay_ms"), at_ms)
        elif subtype == "status":
            if event.get("status") == "compacting":
                if self.compaction is None:
                    self.compaction = self._next(at_ms)
            else:
                self.compaction = None
        elif subtype == "compact_boundary":
            self.compaction = None

    def _touch_task(self, event: dict[str, Any], at_ms: int) -> None:
        task_id = event.get("task_id")
        if not isinstance(task_id, str):
            return
        task_type = _str_or_none(event.get("task_type"))
        tool_use_id = _str_or_none(event.get("tool_use_id"))
        task = self.tasks.get(task_id)
        if task is None:
            opened = self._next(at_ms)
            self.tasks[task_id] = _Task(task_type, tool_use_id, at_ms, opened.seq)
            return
        task.task_type = task.task_type or task_type
        task.tool_use_id = task.tool_use_id or tool_use_id

    def _update_task(self, event: dict[str, Any], at_ms: int) -> None:
        task_id = event.get("task_id")
        if not isinstance(task_id, str):
            return
        patch = event.get("patch")
        statuses = [
            event.get("status"),
            patch.get("status") if isinstance(patch, dict) else None,
        ]
        if any(status in TERMINAL_TASK_STATUSES for status in statuses):
            self.tasks.pop(task_id, None)
            self.background.pop(task_id, None)
            return
        self._touch_task(event, at_ms)

    def _observe_background(self, tasks: Any, at_ms: int) -> None:
        if not isinstance(tasks, list):
            if self.background_unreadable is None:
                self.background_unreadable = self._next(at_ms)
            return
        self.background_unreadable = None
        listed: dict[str, _Opened] = {}
        idless = False
        for entry in tasks:
            task_id = entry.get("task_id") if isinstance(entry, dict) else None
            if not isinstance(task_id, str):
                idless = True
                continue
            task_type = _str_or_none(entry.get("task_type"))
            kept = self.background.get(task_id) or listed.get(task_id)
            if kept is None:
                kept = self._next(at_ms)
            kept.task_type = kept.task_type or task_type
            listed[task_id] = kept
        self.background = listed
        if not idless:
            self.background_idless = None
        elif self.background_idless is None:
            self.background_idless = self._next(at_ms)

    def _observe_retry(self, delay: Any, at_ms: int) -> None:
        opened = self._next(at_ms)
        if _is_u64(delay):
            raw = min(delay + RETRY_MARGIN_MS, EXTENDED_MS)
            self.retry = Item("api_retry", None, "bounded", raw, at_ms, opened.seq)
        else:
            self.retry = Item(
                "api_retry", None, "extended", EXTENDED_MS, at_ms, opened.seq
            )

    def _call_item(self, call_id: str, call: _Call) -> Item:
        name = call.name
        if name is None:
            return Item(
                "unknown tool",
                call_id,
                "extended",
                EXTENDED_MS,
                call.opened_at,
                call.seq,
            )
        is_ask = name.startswith("mcp__") and name.split("__")[-1] == "devflow_ask"
        if name in SHORT_TOOLS or is_ask:
            return Item(name, call_id, "short", 0, call.opened_at, call.seq)
        if name == "Bash" and not call.background:
            timeout = call.timeout if _is_u64(call.timeout) else BASH_DEFAULT_MS
            raw = min(timeout + BASH_MARGIN_MS, EXTENDED_MS)
            return Item(name, call_id, "bounded", raw, call.opened_at, call.seq)
        return Item(name, call_id, "extended", EXTENDED_MS, call.opened_at, call.seq)

    def _covered_by_bash_call(self, task: _Task) -> bool:
        if task.task_type != "local_bash" or task.tool_use_id is None:
            return False
        call = self.calls.get(task.tool_use_id)
        return call is not None and call.name == "Bash" and not call.background

    def items(self) -> list[Item]:
        """Every open item with its class and capped raw limit (short-class items carry 0)."""
        found = [self._call_item(call_id, call) for call_id, call in self.calls.items()]
        for task_id, task in self.tasks.items():
            if not self._covered_by_bash_call(task):
                label = f"task {task.task_type or 'untyped'}"
                found.append(
                    Item(
                        label,
                        task_id,
                        "extended",
                        EXTENDED_MS,
                        task.opened_at,
                        task.seq,
                    )
                )
        for item_id, opened in self.attached.items():
            found.append(
                Item(
                    "attached partway",
                    item_id,
                    "extended",
                    EXTENDED_MS,
                    opened.opened_at,
                    opened.seq,
                )
            )
        for task_id, opened in self.background.items():
            if task_id not in self.tasks:
                label = f"task {opened.task_type or 'untyped'}"
                found.append(
                    Item(
                        label,
                        task_id,
                        "extended",
                        EXTENDED_MS,
                        opened.opened_at,
                        opened.seq,
                    )
                )
        singles = (
            ("task untyped", self.background_idless),
            ("background tasks unreadable", self.background_unreadable),
            ("compaction", self.compaction),
        )
        for label, opened in singles:
            if opened is not None:
                found.append(
                    Item(
                        label,
                        None,
                        "extended",
                        EXTENDED_MS,
                        opened.opened_at,
                        opened.seq,
                    )
                )
        found.extend(item for item in (self.transient, self.retry) if item is not None)
        return found

    def budget_in_force(self, short_ms: int) -> Budget:
        """The largest limit in force (capped raw, floored at short), ties to the latest opened."""
        best: Budget = Budget("short", short_ms, None)
        best_seq = -1
        for item in self.items():
            limit = max(item.capped_raw_ms, short_ms)
            if limit > best.limit_ms or (
                limit == best.limit_ms and item.seq > best_seq
            ):
                best, best_seq = Budget(item.cls, limit, item), item.seq
        return best

    def largest_capped_raw_ms(self) -> int:
        """The largest capped raw limit open, short-class items counting 0; 0 with nothing open."""
        return max((item.capped_raw_ms for item in self.items()), default=0)


def kill_text(budget: Budget, silence_ms: int, at_ms: int) -> str:
    """``{class} budget {s}s, silent {s}s, {open text}`` as 54.2-01 renders an IdleKill."""
    item = budget.item
    if item is None:
        open_text = "nothing open"
    else:
        described = bound_text(item.label)
        if item.item_id is not None:
            described += " " + bound_text(item.item_id)
        age_secs = max(at_ms - item.opened_at, 0) // MS_PER_SEC
        open_text = f"open: {described}, age {age_secs}s"
    return (
        f"{budget.cls} budget {budget.limit_ms // MS_PER_SEC}s, "
        f"silent {silence_ms // MS_PER_SEC}s, {open_text}"
    )


def judge_stream(events: Sequence[Event], short_ms: int) -> StreamJudgement:
    """Judge every gap before each line by the budget in force after the previous line."""
    tracker = Tracker()
    previous = 0
    kill: Kill | None = None
    kill_line: int | None = None
    min_surviving = 0
    for index, (at_ms, event) in enumerate(events):
        gap = at_ms - previous
        budget = tracker.budget_in_force(short_ms)
        if kill is None and gap >= budget.limit_ms:
            kill, kill_line = Kill(budget, previous + budget.limit_ms), index
        if tracker.largest_capped_raw_ms() <= gap:
            min_surviving = max(min_surviving, gap + 1)
        tracker.observe(event, at_ms)
        previous = at_ms
    return StreamJudgement(kill, kill_line, min_surviving)


def control_kill_text(events: Sequence[Event], short_ms: int) -> str:
    """The kill of the stream ``events`` followed by silence: at last offset + limit."""
    tracker = Tracker()
    for at_ms, event in events:
        tracker.observe(event, at_ms)
    last = events[-1][0] if events else 0
    budget = tracker.budget_in_force(short_ms)
    return kill_text(budget, budget.limit_ms, last + budget.limit_ms)


@dataclass(frozen=True)
class SourceLine:
    """One source line: 1-based index in its source, arrival offset and raw text."""

    index: int
    at_ms: int
    raw: str


@dataclass(frozen=True)
class Fixture:
    """A fixture computed in memory: its header and its event lines."""

    header: dict[str, Any]
    lines: list[dict[str, Any]]
    judgement: StreamJudgement
    kill_marker_before: bool


class BuildError(Exception):
    """A source that cannot become a fixture; the message names the fixture, never content."""


def _read_lines(path: Path) -> list[str]:
    return path.read_text(encoding="utf-8").splitlines()


def _load_trial(path: Path) -> list[SourceLine]:
    lines = []
    for index, wrapper in enumerate(_read_lines(path), start=1):
        record = json.loads(wrapper)
        lines.append(SourceLine(index, int(record["ms"]), str(record["line"])))
    return lines


def _load_capture(path: Path) -> list[SourceLine]:
    raw_lines = _read_lines(path)
    offsets = derive_capture_offsets(raw_lines)
    return [
        SourceLine(index, at_ms, raw)
        for index, (at_ms, raw) in enumerate(
            zip(offsets, raw_lines, strict=True), start=1
        )
    ]


def _parse(raw: str) -> tuple[bool, Any]:
    try:
        return True, json.loads(raw)
    except ValueError:
        return False, None


def _claude_code_version(parsed: Sequence[Any]) -> str | None:
    for value in parsed:
        if (
            isinstance(value, dict)
            and value.get("type") == "system"
            and value.get("subtype") == "init"
        ):
            return _str_or_none(value.get("claude_code_version"))
    return None


def _compute_fixture(
    entry: ManifestEntry, source: list[SourceLine], short_secs: int
) -> Fixture:
    parsed_all = [_parse(line.raw) for line in source]
    markers = [ok and is_top_level_result_marker(value) for ok, value in parsed_all]
    version = _claude_code_version([value for ok, value in parsed_all if ok])
    if version is None:
        raise BuildError(f"{entry.fixture} has no system/init claude_code_version")
    kept = [
        (line, parsed)
        for line, parsed in zip(source, parsed_all, strict=True)
        if line.index != entry.drop_line
    ]
    closing = next(
        (
            pos
            for pos, (line, _) in enumerate(kept, start=1)
            if line.index == entry.closing_line
        ),
        None,
    )
    if closing is None:
        raise BuildError(
            f"{entry.fixture} closing line {entry.closing_line} is not a kept line"
        )
    events: list[Event] = [
        (line.at_ms, scrub_event(value) if ok else None) for line, (ok, value) in kept
    ]
    short_ms = short_secs * MS_PER_SEC
    judgement = judge_stream(events, short_ms)
    kill_marker_before = False
    if judgement.kill_line is not None:
        gap_end = kept[judgement.kill_line][0].index
        kill_marker_before = any(markers[: gap_end - 1])
    header: dict[str, Any] = {
        "fixture": entry.fixture,
        "claude_code": version,
        "source": CAPTURE_SOURCE
        if entry.kind == "capture"
        else f"trial:{entry.fixture}",
        "timing": "derived" if entry.kind == "capture" else "recorded",
        "closing_line": closing,
        "short_secs": short_secs,
        "expect_kill_text": control_kill_text(events[: closing - 1], short_ms),
        "min_surviving_short_ms": judgement.min_surviving_short_ms,
        "marker_before_cut": any(markers[: entry.closing_line - 1]),
    }
    if entry.kind == "capture":
        header["derived_note"] = DERIVED_NOTE
    lines = [
        {"at_ms": at_ms, "event": event}
        if event is not None
        else {"at_ms": at_ms, "unparseable": True}
        for at_ms, event in events
    ]
    return Fixture(header, lines, judgement, kill_marker_before)


def _source_for(
    entry: ManifestEntry, trials_dir: Path, capture_path: Path | None
) -> list[SourceLine]:
    if entry.kind == "capture":
        if capture_path is None:
            raise BuildError(f"{entry.fixture} needs --capture")
        return _load_capture(capture_path)
    return _load_trial(trials_dir / entry.fixture / "out.jsonl")


def build(
    manifest: Sequence[ManifestEntry],
    trials_dir: Path,
    capture_path: Path | None,
    out_dir: Path,
    short_secs: int,
    out: TextIO,
) -> int:
    """Compute every fixture, then write all of them or none."""
    fixtures: list[Fixture] = []
    try:
        for entry in manifest:
            source = _source_for(entry, trials_dir, capture_path)
            fixtures.append(_compute_fixture(entry, source, short_secs))
    except (BuildError, OSError, ValueError, KeyError) as error:
        message = str(error) if isinstance(error, BuildError) else type(error).__name__
        print(f"ERROR {message}", file=out)
        return 1
    lowest = max(
        [FLOOR_SHORT_SECS]
        + [math.ceil(f.judgement.min_surviving_short_ms / MS_PER_SEC) for f in fixtures]
    )
    killed = [f for f in fixtures if f.judgement.kill is not None]
    if killed:
        for fixture in killed:
            assert fixture.judgement.kill is not None
            flag = "true" if fixture.kill_marker_before else "false"
            print(
                f"KILLED {fixture.header['fixture']} {fixture.judgement.kill.text()}; "
                f"marker before the gap: {flag}",
                file=out,
            )
        print(f"LOWEST {lowest}", file=out)
        return 1
    out_dir.mkdir(parents=True, exist_ok=True)
    for fixture in fixtures:
        _write_lines(
            out_dir / f"{fixture.header['fixture']}.jsonl",
            [fixture.header, *fixture.lines],
        )
    print(
        f"wrote {len(fixtures)} fixtures at short {short_secs}s; corpus survives from {lowest}s",
        file=out,
    )
    return 0


TOKEN_RE = re.compile(r"[a-z][a-z0-9_]{0,63}")
ID_RE = re.compile(r"[A-Za-z0-9_-]{1,128}")
NAME_RE = re.compile(r"[A-Za-z0-9_.:-]{1,128}")
STATUS_RE = re.compile(r"[a-z_]{1,32}")
VERSION_RE = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
KILL_TEXT_RE = re.compile(
    r"(short|bounded|extended) budget [0-9]+s, silent [0-9]+s, (nothing open|open: .{1,200})"
)

Leaf = Callable[[Any], bool]


def _matches(pattern: re.Pattern[str]) -> Leaf:
    return lambda value: isinstance(value, str) and pattern.fullmatch(value) is not None


def _uint(value: Any) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value >= 0


def _boolean(value: Any) -> bool:
    return isinstance(value, bool)


def _or_null(leaf: Leaf) -> Leaf:
    return lambda value: value is None or leaf(value)


TOKEN = _matches(TOKEN_RE)
ID = _matches(ID_RE)
STATUS = _or_null(_matches(STATUS_RE))
EVENT_SPEC: dict[str, Any] = {
    "type": TOKEN,
    "subtype": TOKEN,
    "parent_tool_use_id": _or_null(ID),
    "tool_use_id": ID,
    "task_id": ID,
    "task_type": TOKEN,
    "status": STATUS,
    "retry_delay_ms": _uint,
    "patch": {"status": STATUS},
    "tasks": [{"task_id": ID, "task_type": TOKEN}],
    "message": {
        "content": [
            {
                "type": TOKEN,
                "id": ID,
                "name": _matches(NAME_RE),
                "tool_use_id": ID,
                "input": {"timeout": _uint, "run_in_background": _boolean},
            }
        ]
    },
}


def _check_value(value: Any, spec: Any, path: str, findings: list[str]) -> None:
    if isinstance(spec, dict):
        if not isinstance(value, dict):
            findings.append(f"BAD {path}")
            return
        for key, child in value.items():
            if key not in spec:
                findings.append(f"LEAK {path}.{key}")
            else:
                _check_value(child, spec[key], f"{path}.{key}", findings)
    elif isinstance(spec, list):
        if not isinstance(value, list):
            findings.append(f"BAD {path}")
            return
        for position, child in enumerate(value):
            _check_value(child, spec[0], f"{path}[{position}]", findings)
    elif not spec(value):
        findings.append(f"BAD {path}")


def _header_spec(entry: ManifestEntry) -> dict[str, Leaf]:
    source = CAPTURE_SOURCE if entry.kind == "capture" else f"trial:{entry.fixture}"
    spec: dict[str, Leaf] = {
        "fixture": lambda value: value == entry.fixture,
        "claude_code": _matches(VERSION_RE),
        "source": lambda value: value == source,
        "timing": lambda value: value in ("recorded", "derived"),
        "closing_line": _uint,
        "short_secs": _uint,
        "expect_kill_text": _matches(KILL_TEXT_RE),
        "min_surviving_short_ms": _uint,
        "marker_before_cut": _boolean,
    }
    if entry.kind == "capture":
        spec["derived_note"] = lambda value: value == DERIVED_NOTE
    return spec


def _check_header(header: Any, entry: ManifestEntry, findings: list[str]) -> None:
    spec = _header_spec(entry)
    if not isinstance(header, dict):
        findings.append("BAD L1")
        return
    _check_value(header, spec, "L1", findings)
    findings.extend(f"MISSING L1.{key}" for key in spec if key not in header)


def _check_event_line(
    record: Any, path: str, previous: int, findings: list[str]
) -> int:
    if not isinstance(record, dict):
        findings.append(f"BAD {path}")
        return previous
    for key in record:
        if key not in ("at_ms", "event", "unparseable"):
            findings.append(f"LEAK {path}.{key}")
    at_ms = record.get("at_ms")
    if "at_ms" not in record:
        findings.append(f"MISSING {path}.at_ms")
    elif not _uint(at_ms) or at_ms < previous:
        findings.append(f"BAD {path}.at_ms")
    if ("event" in record) == ("unparseable" in record):
        findings.append(f"BAD {path}.event")
    elif "unparseable" in record and record["unparseable"] is not True:
        findings.append(f"BAD {path}.unparseable")
    elif "event" in record:
        _check_value(record["event"], EVENT_SPEC, f"{path}.event", findings)
    return at_ms if _uint(at_ms) and at_ms >= previous else previous


def _check_file(path: Path, entry: ManifestEntry) -> list[str]:
    findings: list[str] = []
    rows = _read_lines(path)
    if not rows:
        return ["MISSING L1"]
    parsed: list[Any] = []
    for number, row in enumerate(rows, start=1):
        ok, value = _parse(row)
        if not ok:
            findings.append(f"BAD L{number}")
        parsed.append(value)
    _check_header(parsed[0], entry, findings)
    previous = 0
    for number, record in enumerate(parsed[1:], start=2):
        previous = _check_event_line(record, f"L{number}", previous, findings)
    header = parsed[0] if isinstance(parsed[0], dict) else {}
    closing = header.get("closing_line")
    if _uint(closing) and not 1 <= closing <= len(rows) - 1:
        findings.append("BAD L1.closing_line")
    return findings


def check(
    fixture_dir: Path, out: TextIO, manifest: Sequence[ManifestEntry] = MANIFEST
) -> int:
    """Refuse any key outside the allow-list (LEAK), any value outside its shape (BAD), any missing file or key (MISSING)."""
    expected = {f"{entry.fixture}.jsonl": entry for entry in manifest}
    present = (
        {path.name for path in fixture_dir.iterdir()} if fixture_dir.is_dir() else set()
    )
    findings: list[str] = []
    for name in sorted(present - expected.keys()):
        findings.append(f"BAD {name} file")
    for name in sorted(expected.keys() - present):
        findings.append(f"MISSING {name} file")
    for name in sorted(present & expected.keys()):
        for finding in _check_file(fixture_dir / name, expected[name]):
            kind, _, where = finding.partition(" ")
            findings.append(f"{kind} {name} {where}")
    for finding in findings:
        print(finding, file=out)
    if findings:
        return 1
    print(f"check: {len(manifest)} fixtures clean", file=out)
    return 0


# --- end implementation ---------------------------------------------------- #


def _write_lines(path: Path, objects: Sequence[Any]) -> None:
    path.write_text(
        "".join(json.dumps(o, ensure_ascii=False) + "\n" for o in objects), "utf-8"
    )


def _trial_line(ms: int, event: Any) -> dict[str, Any]:
    return {"ms": ms, "line": json.dumps(event)}


def _init(version: str = "9.9.9") -> dict[str, Any]:
    return {"type": "system", "subtype": "init", "claude_code_version": version}


def _assistant(*blocks: dict[str, Any], parent: str | None = None) -> dict[str, Any]:
    return {
        "type": "assistant",
        "parent_tool_use_id": parent,
        "message": {"content": list(blocks)},
    }


def _tool_use(call_id: str, name: str | None = None, **inp: Any) -> dict[str, Any]:
    block: dict[str, Any] = {"type": "tool_use", "id": call_id, "input": inp}
    if name is not None:
        block["name"] = name
    return block


def _tool_result(call_id: str) -> dict[str, Any]:
    return {
        "type": "user",
        "message": {"content": [{"type": "tool_result", "tool_use_id": call_id}]},
    }


def _clean_corpus(directory: Path) -> None:
    for entry in MANIFEST:
        header: dict[str, Any] = {
            "fixture": entry.fixture,
            "claude_code": "2.1.332",
            "source": f"trial:{entry.fixture}",
            "timing": "recorded",
            "closing_line": 1,
            "short_secs": 120,
            "expect_kill_text": "short budget 120s, silent 120s, nothing open",
            "min_surviving_short_ms": 1,
            "marker_before_cut": False,
        }
        if entry.kind == "capture":
            header.update(
                claude_code="2.1.331",
                source=CAPTURE_SOURCE,
                timing="derived",
                derived_note=DERIVED_NOTE,
            )
        _write_lines(
            directory / f"{entry.fixture}.jsonl",
            [header, {"at_ms": 0, "event": {"type": "system", "subtype": "init"}}],
        )


class ScrubTests(unittest.TestCase):
    def test_scrub_keeps_only_the_allow_listed_keys(self) -> None:
        raw = {
            "type": "assistant",
            "prompt": "p",
            "description": "d",
            "cwd": "/home/someone",
            "session_id": "s",
            "uuid": "u",
            "message": {
                "content": [
                    {"type": "text", "text": "hello"},
                    _tool_use(
                        "toolu_1",
                        "Bash",
                        command="rm -rf x",
                        timeout=5,
                        run_in_background=False,
                    ),
                ]
            },
        }
        self.assertEqual(
            scrub_event(raw),
            {
                "type": "assistant",
                "message": {
                    "content": [
                        {"type": "text"},
                        {
                            "type": "tool_use",
                            "id": "toolu_1",
                            "name": "Bash",
                            "input": {"timeout": 5, "run_in_background": False},
                        },
                    ]
                },
            },
        )

    def test_bound_text_cuts_at_64_characters(self) -> None:
        self.assertEqual(bound_text("x" * 200), "x" * 63 + "…")
        self.assertEqual(bound_text("a\x1bb"), "a b")

    def test_capture_offsets_are_derived_and_non_decreasing(self) -> None:
        lines = [
            json.dumps({"type": "system", "subtype": "init"}),
            json.dumps({"type": "assistant", "timestamp": "2026-11-29T10:00:00.000Z"}),
            json.dumps({"type": "system", "subtype": "task_progress"}),
            json.dumps({"type": "user", "timestamp": "2026-11-29T10:00:05.500Z"}),
            json.dumps({"type": "system", "subtype": "task_progress"}),
            json.dumps({"type": "assistant", "timestamp": "2026-11-29T10:00:03.000Z"}),
            json.dumps({"type": "user", "timestamp": "2026-11-29T10:00:07.000Z"}),
        ]
        self.assertEqual(
            derive_capture_offsets(lines), [0, 0, 0, 5500, 5500, 5500, 7000]
        )


class CheckTests(unittest.TestCase):
    def _run_check(self, plant: dict[str, Any] | None) -> tuple[int, str]:
        with tempfile.TemporaryDirectory() as scratch:
            directory = Path(scratch)
            _clean_corpus(directory)
            if plant is not None:
                target = directory / "t3_bg_subagent_bash.jsonl"
                with target.open("a", encoding="utf-8") as handle:
                    handle.write(json.dumps(plant) + "\n")
            buffer = io.StringIO()
            code = check(directory, buffer)
            return code, buffer.getvalue()

    def test_check_refuses_a_planted_text_key(self) -> None:
        code, output = self._run_check(
            {"at_ms": 5, "event": {"type": "assistant", "text": "secret prompt"}}
        )
        self.assertEqual(code, 1)
        self.assertIn("LEAK t3_bg_subagent_bash.jsonl L3.event.text", output)
        self.assertNotIn("secret prompt", output)
        clean_code, clean_output = self._run_check(None)
        self.assertEqual(clean_code, 0, clean_output)
        self.assertIn("check: 19 fixtures clean", clean_output)

    def test_check_refuses_a_path_under_an_allowed_key(self) -> None:
        event = _assistant(_tool_use("toolu_2", "Bash", timeout="/private/path"))
        code, output = self._run_check({"at_ms": 5, "event": event})
        self.assertEqual(code, 1)
        self.assertIn(
            "BAD t3_bg_subagent_bash.jsonl L3.event.message.content[0].input.timeout",
            output,
        )
        self.assertNotIn("/private/path", output)

    def test_check_refuses_free_text_in_a_status(self) -> None:
        event = {"type": "system", "subtype": "status", "status": "my secret prompt"}
        code, output = self._run_check({"at_ms": 5, "event": event})
        self.assertEqual(code, 1)
        self.assertIn("BAD t3_bg_subagent_bash.jsonl L3.event.status", output)
        self.assertNotIn("my secret prompt", output)


SHORT_MS = 120 * MS_PER_SEC


class ModelTests(unittest.TestCase):
    def test_model_bounds_a_bash_call_by_its_timeout(self) -> None:
        events: list[Event] = [
            (0, _assistant(_tool_use("b-1", "Bash", timeout=300000))),
            (200000, _tool_result("b-1")),
        ]
        self.assertIsNone(judge_stream(events, SHORT_MS).kill)
        self.assertEqual(
            control_kill_text(events[:1], SHORT_MS),
            "bounded budget 360s, silent 360s, open: Bash b-1, age 360s",
        )

    def test_model_caps_a_declared_timeout_at_the_extended_budget(self) -> None:
        events: list[Event] = [
            (0, _assistant(_tool_use("b-2", "Bash", timeout=99999999999)))
        ]
        self.assertEqual(
            control_kill_text(events, SHORT_MS),
            "bounded budget 1800s, silent 1800s, open: Bash b-2, age 1800s",
        )

    def test_model_refuses_a_silence_past_the_short_budget(self) -> None:
        events: list[Event] = [
            (0, _assistant({"type": "text"})),
            (130000, _assistant({"type": "text"})),
        ]
        judgement = judge_stream(events, SHORT_MS)
        self.assertIsNotNone(judgement.kill)
        assert judgement.kill is not None
        self.assertEqual(
            judgement.kill.text(), "short budget 120s, silent 120s, nothing open"
        )
        self.assertEqual(judgement.kill_line, 1)
        self.assertEqual(judgement.min_surviving_short_ms, 130001)

    def test_model_names_the_latest_opened_of_tied_items(self) -> None:
        events: list[Event] = [
            (0, _assistant(_tool_use("a-1", "Agent"))),
            (
                1000,
                {
                    "type": "system",
                    "subtype": "task_started",
                    "task_id": "t-1",
                    "task_type": "local_agent",
                    "tool_use_id": "a-1",
                },
            ),
        ]
        self.assertEqual(
            control_kill_text(events, SHORT_MS),
            "extended budget 1800s, silent 1800s, open: task local_agent t-1, age 1800s",
        )

    def test_model_keeps_a_relisted_background_tasks_open_time(self) -> None:
        listing = {
            "type": "system",
            "subtype": "background_tasks_changed",
            "tasks": [{"task_id": "b1", "task_type": "local_bash"}],
        }
        events: list[Event] = [(1000, listing), (50000, listing)]
        self.assertEqual(
            control_kill_text(events, SHORT_MS),
            "extended budget 1800s, silent 1800s, open: task local_bash b1, age 1849s",
        )

    def test_model_opens_an_attached_partway_item_under_an_unseen_parent(self) -> None:
        events: list[Event] = [(0, _assistant({"type": "text"}, parent="p-1"))]
        self.assertEqual(
            control_kill_text(events, SHORT_MS),
            "extended budget 1800s, silent 1800s, open: attached partway p-1, age 1800s",
        )

    def test_model_labels_a_tool_use_without_a_name_unknown_tool(self) -> None:
        events: list[Event] = [(0, _assistant(_tool_use("c-2")))]
        self.assertEqual(
            control_kill_text(events, SHORT_MS),
            "extended budget 1800s, silent 1800s, open: unknown tool c-2, age 1800s",
        )


class BuildTests(unittest.TestCase):
    MANIFEST_TWO = (ManifestEntry("s1", "trial", 2), ManifestEntry("s2", "trial", 3))

    def _run_build(self, second_middle: dict[str, Any]) -> tuple[int, str, list[Path]]:
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            for name in ("s1", "s2"):
                (root / "trials" / name).mkdir(parents=True)
            _write_lines(
                root / "trials" / "s1" / "out.jsonl",
                [
                    _trial_line(1000, _init()),
                    _trial_line(2000, _assistant({"type": "text"})),
                ],
            )
            _write_lines(
                root / "trials" / "s2" / "out.jsonl",
                [
                    _trial_line(1000, _init()),
                    _trial_line(1000, second_middle),
                    _trial_line(131000, _assistant({"type": "text"})),
                ],
            )
            out_dir = root / "out"
            out_dir.mkdir()
            buffer = io.StringIO()
            code = build(self.MANIFEST_TWO, root / "trials", None, out_dir, 120, buffer)
            return code, buffer.getvalue(), sorted(out_dir.iterdir())

    def test_build_writes_nothing_when_any_stream_is_killed(self) -> None:
        code, output, written = self._run_build(_assistant({"type": "text"}))
        self.assertEqual(code, 1)
        self.assertIn(
            "KILLED s2 short budget 120s, silent 120s, nothing open; marker before the gap: false",
            output,
        )
        self.assertNotIn("KILLED s1", output)
        self.assertIn("LOWEST 131", output)
        self.assertEqual(written, [])

    def test_a_killed_gap_after_a_result_marker_says_so(self) -> None:
        marker = {
            "type": "result",
            "subtype": "success",
            "result": 'done\nDEVFLOW_RESULT: {"status": "success"}',
        }
        code, output, written = self._run_build(marker)
        self.assertEqual(code, 1)
        self.assertIn(
            "KILLED s2 short budget 120s, silent 120s, nothing open; marker before the gap: true",
            output,
        )
        self.assertEqual(written, [])


TEST_CASES: tuple[type[unittest.TestCase], ...] = (
    ScrubTests,
    CheckTests,
    ModelTests,
    BuildTests,
)


def selftest() -> int:
    """Run the module's unittest cases; 0 when all pass."""
    loader = unittest.TestLoader()
    suite = unittest.TestSuite(
        loader.loadTestsFromTestCase(case) for case in TEST_CASES
    )
    result = unittest.TextTestRunner(verbosity=2, stream=sys.stdout).run(suite)
    return 0 if result.wasSuccessful() else 1


def main(argv: Sequence[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="scrub-idle-trial", description=__doc__.split("\n")[0]
    )
    commands = parser.add_subparsers(dest="command", required=True)
    build_cmd = commands.add_parser(
        "build",
        help="build every fixture, or refuse and print the lowest surviving short budget",
    )
    build_cmd.add_argument("--trials", type=Path, required=True)
    build_cmd.add_argument("--capture", type=Path, required=True)
    build_cmd.add_argument("--out", type=Path, required=True)
    build_cmd.add_argument("--short-secs", type=int, default=DEFAULT_SHORT_SECS)
    check_cmd = commands.add_parser(
        "check", help="check a fixture directory for leaks and shape"
    )
    check_cmd.add_argument("dir", type=Path)
    commands.add_parser("selftest", help="run the unittest cases")
    args = parser.parse_args(argv)
    if args.command == "build":
        return build(
            MANIFEST, args.trials, args.capture, args.out, args.short_secs, sys.stdout
        )
    if args.command == "check":
        return check(args.dir, sys.stdout)
    return selftest()


if __name__ == "__main__":
    sys.exit(main())
