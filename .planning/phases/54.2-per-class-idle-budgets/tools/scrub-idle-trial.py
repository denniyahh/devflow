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
import sys
import tempfile
import unittest
from collections.abc import Sequence
from dataclasses import dataclass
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
    return ""


def scrub_event(raw: Any) -> dict[str, Any]:
    """Keep only the allow-listed structure of one parsed stream event."""
    return {}


def derive_capture_offsets(raw_lines: Sequence[str]) -> list[int]:
    """Offsets (ms) from the first timestamped line; untimestamped lines take the previous offset; never decreasing."""
    return []


def is_top_level_result_marker(raw: Any) -> bool:
    """A top-level ``result`` event whose ``result`` text holds a line starting DEVFLOW_RESULT."""
    return False


class Tracker:
    """The model of the per-class idle budget tracker."""

    def observe(self, event: dict[str, Any] | None, at_ms: int) -> None:
        return None

    def budget_in_force(self, short_ms: int) -> Budget:
        return Budget("short", short_ms, None)

    def largest_capped_raw_ms(self) -> int:
        return 0


def kill_text(budget: Budget, silence_ms: int, at_ms: int) -> str:
    return ""


def judge_stream(events: Sequence[Event], short_ms: int) -> StreamJudgement:
    return StreamJudgement(None, None, 0)


def control_kill_text(events: Sequence[Event], short_ms: int) -> str:
    return ""


def build(
    manifest: Sequence[ManifestEntry],
    trials_dir: Path,
    capture_path: Path | None,
    out_dir: Path,
    short_secs: int,
    out: TextIO,
) -> int:
    return 0


def check(
    fixture_dir: Path, out: TextIO, manifest: Sequence[ManifestEntry] = MANIFEST
) -> int:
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
