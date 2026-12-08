import os
import tempfile
import unittest

import t3_gateway


class TestDeliverablesCollection(unittest.TestCase):
    def test_compute_task_workspace(self):
        ws = t3_gateway.compute_task_workspace("/tmp/nefertiti/user1", "abc-123-456-789-xyz")
        self.assertEqual(ws, "/tmp/nefertiti/user1/t3-abc-123-456-")
        self.assertIsNone(t3_gateway.compute_task_workspace(None, "abc"))
        self.assertIsNone(t3_gateway.compute_task_workspace("   ", "abc"))

    def test_collect_deliverables_filters_hidden_and_symlinks(self):
        with tempfile.TemporaryDirectory() as tmpdir:
            task_ws = os.path.join(tmpdir, "t3-abcdef123456")
            os.makedirs(os.path.join(task_ws, "reports"), exist_ok=True)
            os.makedirs(os.path.join(task_ws, "__pycache__"), exist_ok=True)

            # Valid deliverables
            pdf_path = os.path.join(task_ws, "summary.pdf")
            csv_path = os.path.join(task_ws, "reports", "metrics.csv")
            with open(pdf_path, "wb") as f:
                f.write(b"%PDF-1.4 sample")
            with open(csv_path, "wb") as f:
                f.write(b"col1,col2\n1,2\n")

            # Ignored files
            with open(os.path.join(task_ws, ".secret"), "w") as f:
                f.write("hidden")
            with open(os.path.join(task_ws, "scratch.tmp"), "w") as f:
                f.write("temp")
            with open(os.path.join(task_ws, "__pycache__", "mod.pyc"), "wb") as f:
                f.write(b"pyc")

            # Symlink pointing outside workspace
            outside = os.path.join(tmpdir, "outside.txt")
            with open(outside, "w") as f:
                f.write("should not leak")
            os.symlink(outside, os.path.join(task_ws, "escape.txt"))

            items = t3_gateway.collect_task_deliverables(task_ws)
            names = [i["name"] for i in items]
            self.assertEqual(names, ["reports/metrics.csv", "summary.pdf"])
            by_name = {i["name"]: i for i in items}
            self.assertEqual(by_name["summary.pdf"]["file_type"], "application/pdf")
            self.assertEqual(by_name["reports/metrics.csv"]["file_type"], "text/csv")
            self.assertEqual(by_name["summary.pdf"]["size_bytes"], len(b"%PDF-1.4 sample"))
            self.assertTrue(os.path.isabs(by_name["summary.pdf"]["local_path"]))

    def test_collect_missing_workspace_returns_empty(self):
        self.assertEqual(t3_gateway.collect_task_deliverables("/nonexistent/nefertiti/path"), [])
        self.assertEqual(t3_gateway.collect_task_deliverables(None), [])


if __name__ == "__main__":
    unittest.main()
