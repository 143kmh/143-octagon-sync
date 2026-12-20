"""Black-box CLI regression tests. No accounts or network; JSON is synthetic.
Usage: python scripts/test_cli_contract.py [path to the packaged GUI+CLI executable]
"""
import argparse
import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path


class CliContract(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.home = Path(self.temp.name)
        self.steam = self.home / "Steam"
        self.normal = self.steam / "steamapps/common/Aimbeast/Aimbeast/Trainer/Statistics/Normal"
        self.normal.mkdir(parents=True)
        self.ranked = self.normal.parent / "Ranked"
        self.ranked.mkdir()
        self.env = dict(os.environ, HOME=str(self.home), XDG_DATA_HOME=str(self.home),
                        **{k: str(self.home) for k in ("ProgramFiles(x86)", "ProgramFiles", "ProgramW6432")})

    def cli(self, *args, stdin="", ok=True):
        p = subprocess.run([str(BINARY), *map(str,args)], input=stdin, text=True,
                           encoding="utf-8", errors="replace", capture_output=True,
                           cwd=self.home, env=self.env, timeout=10)
        self.assertEqual(p.returncode == 0, ok, f"exit={p.returncode}\n{p.stdout}\n{p.stderr}")
        return p.stdout + p.stderr

    def test_discovery_two_libraries_requires_explicit_choice(self):
        second = self.home / "Library with space"
        found = second / "steamapps/common/Aimbeast/Trainer/Statistics/Normal"
        found.mkdir(parents=True)
        (self.steam/"steamapps/libraryfolders.vdf").write_text(
            '"libraryfolders" { "1" { "path" ' + json.dumps(str(second), ensure_ascii=False) + ' } }',
            encoding="utf-8")
        paths = self.cli("locate", self.steam).splitlines()
        self.assertEqual(len(paths), 2)
        for expected in (self.normal, found):
            self.assertEqual(sum(Path(p).samefile(expected) for p in paths), 1)
        msg = self.cli("watch", self.steam, ok=False)
        self.assertIn("Multiple",msg)
        self.assertNotIn("Paste your Octagon upload token",msg)

    def test_watch_cancel_without_upload(self):
        result = self.cli("watch", self.normal, "qa-123", stdin="NO\n")
        self.assertIn("WATCH",result)
        self.assertNotIn("Paste your Octagon upload token",result)
        self.assertFalse(list(self.normal.iterdir()))

    def test_list_direct_json_only(self):
        (self.normal/"nested").mkdir()
        (self.normal/"nested"/"below.json").write_text("{}")
        (self.normal/"b.json").write_text("{}")
        (self.normal/"a.JSON").write_text("{}")
        (self.normal/"notes.txt").write_text("fixture")
        self.assertEqual(self.cli("list", self.normal).splitlines(),["a.JSON","b.json"])

    def test_partial_then_complete_utf16_resubmission_canceled(self):
        file=self.normal/"history.json"
        file.write_bytes(b'\xff\xfe{')
        partial=self.cli("submit", self.normal, "qa-match", file.name, ok=False)
        self.assertNotIn("Type SEND", partial)
        content=json.dumps({"Date":["3/12/2026"],"Score":[500],"ExtraScore":[0],"Accuracy":[90],"CriticalRate":[0],"Damage":[5],"Kills":[1],"TTK":[0],"TBK":[1],"DistanceTraveled":[0]})
        for endian,bom in (("utf-16-le",b'\xff\xfe'),("utf-16-be",b'\xfe\xff')):
            file.write_bytes(bom+content.encode(endian))
            good=self.cli("submit", self.normal, "qa-match", file.name, file.name, stdin="NO\n")
            self.assertIn("Canceled",good)
            self.assertEqual(good.count("history.json ("),1)
            self.assertNotIn("Paste your Octagon upload token",good)
            self.assertEqual(file.read_bytes(),bom+content.encode(endian))

    def test_missing_path_and_ranked_are_not_implicit_normal(self):
        self.cli("locate",self.home/"absent",ok=False)
        self.cli("locate",self.ranked,ok=False)
        self.assertTrue(Path(self.cli("locate",self.normal).strip()).samefile(self.normal))


if __name__ == "__main__":
    ap=argparse.ArgumentParser()
    ap.add_argument("binary",type=Path,nargs="?",default=Path("target/release") / ("octagon-sync.exe" if os.name=="nt" else "octagon-sync"))
    opts=ap.parse_args()
    BINARY=opts.binary.resolve(strict=True)
    unittest.main(argv=["test_cli_contract"],verbosity=2)
