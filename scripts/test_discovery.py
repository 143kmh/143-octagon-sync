"""Test the distributed executable's locate and consent-gated watch commands."""
import os
from pathlib import Path
import subprocess
import tempfile

binary = (Path("target/release") / ("octagon-sync.exe" if os.name == "nt" else "octagon-sync")).resolve()
with tempfile.TemporaryDirectory() as root:
    test = Path(root)
    steam = test / "Steam"
    normal = steam / "steamapps/common/Aimbeast/Aimbeast/Trainer/Statistics/Normal"
    normal.mkdir(parents=True)
    ranked = normal.parent / "Ranked"
    ranked.mkdir()
    for selected in (steam, normal):
        result = subprocess.run([binary, "locate", selected], capture_output=True, text=True, check=True, timeout=15)
        assert Path(result.stdout.strip()).samefile(normal), result.stdout
    rejected = subprocess.run([binary, "locate", ranked], capture_output=True, text=True, timeout=15)
    assert rejected.returncode != 0, rejected.stdout
    env = {**os.environ, "HOME": str(test), "XDG_DATA_HOME": str(test),
           "ProgramFiles(x86)": str(test), "ProgramFiles": str(test), "ProgramW6432": str(test)}
    result = subprocess.run([binary, "locate"], capture_output=True, text=True, check=True, timeout=15, env=env)
    assert Path(result.stdout.strip()).samefile(normal), result.stdout
    canceled = subprocess.run([binary, "watch", steam], input="NO\n", capture_output=True,
                              text=True, check=True, timeout=15)
    assert "Type WATCH to start" in canceled.stdout
    assert "Paste your Octagon upload token" not in (canceled.stdout + canceled.stderr)
    print("CLI smoke passed: parent-folder and automatic locate, Ranked rejection, no token prompt without WATCH.")
