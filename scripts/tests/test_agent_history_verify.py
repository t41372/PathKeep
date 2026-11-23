"""Isolated guards keep scale artifacts truthful before expensive full-scale runs.

Failure modes specified before the fix: missing .git aborts verification before the
CLI runs; absent provenance is misreported as a clean checkout; or the fallback
loses the source/binary fingerprints needed to identify an offloaded build.
Search success must reject omitted middle events, duplicate tail events, incomplete
coverage, a bash command search missed, and a write call's contents or toolResults
that search found, even when an otherwise plausible count is returned.
"""

import hashlib
import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch


RUNNER = Path(__file__).resolve().parents[1] / "agent-history-verify.py"
SPEC = importlib.util.spec_from_file_location("agent_history_verify", RUNNER)
verify = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(verify)


class SourceArchiveProvenanceTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory(prefix="agent-history-provenance-")
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.source = self.root / "src-tauri/crates/agent-history/src/lib.rs"
        self.source.parent.mkdir(parents=True)
        self.source_bytes = b"pub fn fixture() -> u8 { 42 }\n"
        self.source.write_bytes(self.source_bytes)
        self.binary = self.root / "pathkeep-agent-history"
        self.binary_bytes = b"synthetic-agent-history-binary\x00version-one"
        self.binary.write_bytes(self.binary_bytes)
        self.repo = patch.object(verify, "REPO", self.root)
        self.repo.start()
        self.addCleanup(self.repo.stop)

    def test_source_archive_reports_unknown_git_provenance_and_real_digests(self):
        self.assertFalse((self.root / ".git").exists())
        result = verify.build_fingerprint(self.binary)

        self.assertEqual(result["git_provenance"], "unavailable")
        self.assertTrue(result["source_archive"])
        self.assertIsNone(result["git_head"])
        self.assertIsNone(result["git_dirty"])
        self.assertIsNone(result["git_status_sha256"])
        expected_source = hashlib.sha256(
            b"src-tauri/crates/agent-history/src/lib.rs" + self.source_bytes
        ).hexdigest()
        self.assertEqual(result["source_tree_sha256"], expected_source)
        self.assertEqual(result["binary_sha256"], hashlib.sha256(self.binary_bytes).hexdigest())
        self.assertEqual(result["binary_bytes"], len(self.binary_bytes))

    def test_archive_digests_are_repeatable_and_track_source_and_binary_independently(self):
        before = verify.build_fingerprint(self.binary)
        self.assertEqual(verify.build_fingerprint(self.binary), before)

        self.source.write_bytes(b"pub fn fixture() -> u8 { 43 }\n")
        source_changed = verify.build_fingerprint(self.binary)
        self.assertNotEqual(source_changed["source_tree_sha256"], before["source_tree_sha256"])
        self.assertEqual(source_changed["binary_sha256"], before["binary_sha256"])

        self.binary.write_bytes(b"synthetic-agent-history-binary\x00version-two")
        binary_changed = verify.build_fingerprint(self.binary)
        self.assertEqual(binary_changed["source_tree_sha256"], source_changed["source_tree_sha256"])
        self.assertNotEqual(binary_changed["binary_sha256"], source_changed["binary_sha256"])


class SyntheticSearchCoverageTests(unittest.TestCase):
    """A searchable tail alone cannot prove that all middle events were indexed, and
    search must cover what the person and the agent wrote and the commands it ran, not
    the rest of the tool's part. Of 7 records, 2 are toolResults, so 5 are searched; of
    the 2 tool calls, the first is a bash command."""

    NOTHING = {"total": 0, "complete": True}
    ONE_COMMAND = {"total": 1, "complete": True}

    def check(self, tail, unicode, shell=ONE_COMMAND, tool_input=NOTHING, tool_output=NOTHING):
        verify.require_synthetic_search_coverage(7, tail, unicode, shell, tool_input, tool_output)

    def test_the_fixture_has_the_counted_calls(self):
        calls = [verify.tool_call(n)["name"] for n in range(2)]
        self.assertEqual(calls, ["bash", "write"])
        self.assertEqual([verify.shell_calls(n) for n in (1, 2, 5, 6, 9, 10, 13, 14)],
                         [0, 1, 1, 1, 1, 2, 2, 2])

    def test_a_missed_shell_command_rejects_the_scale_result(self):
        with self.assertRaisesRegex(verify.VerificationFailure,
                                    "synthetic_shell_command_not_searchable"):
            self.check({"total": 1, "complete": True}, {"total": 5, "complete": True},
                       shell={"total": 0, "complete": True})

    def test_exact_searched_total_and_single_tail_are_accepted(self):
        self.check({"total": 1, "complete": True}, {"total": 5, "complete": True})

    def test_missing_middle_event_rejects_the_scale_result(self):
        with self.assertRaisesRegex(verify.VerificationFailure, "synthetic_unicode_not_searchable"):
            self.check({"total": 1, "complete": True}, {"total": 4, "complete": True})

    def test_tool_results_counted_as_searched_reject_the_scale_result(self):
        with self.assertRaisesRegex(verify.VerificationFailure, "synthetic_unicode_not_searchable"):
            self.check({"total": 1, "complete": True}, {"total": 7, "complete": True})

    def test_duplicated_tail_rejects_the_scale_result(self):
        with self.assertRaisesRegex(verify.VerificationFailure, "synthetic_tail_not_searchable"):
            self.check({"total": 2, "complete": True}, {"total": 5, "complete": True})

    def test_matching_count_with_incomplete_unicode_coverage_is_rejected(self):
        with self.assertRaisesRegex(verify.VerificationFailure, "synthetic_unicode_not_searchable"):
            self.check({"total": 1, "complete": True}, {"total": 5, "complete": False})

    def test_a_found_tool_input_rejects_the_scale_result(self):
        with self.assertRaisesRegex(verify.VerificationFailure, "synthetic_tool_input_searchable"):
            self.check({"total": 1, "complete": True}, {"total": 5, "complete": True},
                       tool_input={"total": 2, "complete": True})

    def test_a_found_tool_output_rejects_the_scale_result(self):
        with self.assertRaisesRegex(verify.VerificationFailure, "synthetic_tool_output_searchable"):
            self.check({"total": 1, "complete": True}, {"total": 5, "complete": True},
                       tool_output={"total": 2, "complete": True})

    def test_a_tool_search_that_did_not_finish_rejects_the_scale_result(self):
        with self.assertRaisesRegex(verify.VerificationFailure, "synthetic_tool_output_searchable"):
            self.check({"total": 1, "complete": True}, {"total": 5, "complete": True},
                       tool_output={"total": 0, "complete": False})


if __name__ == "__main__":
    unittest.main()
