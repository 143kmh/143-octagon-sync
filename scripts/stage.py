"""CI artifact staging only; not part of the client executable."""
import hashlib
import os
import pathlib
import platform
import shutil
import subprocess
import sys

variant = sys.argv[1]
if variant not in {"cli", "gui"}:
    raise SystemExit("Invalid variant")
suffix = ".exe" if os.name == "nt" else ""
source = pathlib.Path("target/release") / ("octagon-sync" + suffix)
target = pathlib.Path("dist") / variant
target.mkdir(parents=True, exist_ok=True)
binary = target / ("octagon-sync-" + variant + suffix)
shutil.copyfile(source, binary)
if os.name != "nt":
    binary.chmod(0o755)
shutil.copyfile("Cargo.lock", target / "Cargo.lock")
shutil.copyfile("LICENSE", target / "LICENSE")
(target / "BUILD.txt").write_text(
    "Source: " + subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip()
    + "\nPlatform: " + platform.system() + " " + platform.machine()
    + "\nVariant: " + variant
    + "\n" + subprocess.check_output(["rustc", "+1.100.1", "-Vv"], text=True),
    encoding="utf-8",
)
lines = []
for file in sorted(target.iterdir()):
    if file.is_file() and file.name != "SHA256SUMS":
        lines.append(hashlib.sha256(file.read_bytes()).hexdigest() + "  " + file.name)
(target / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="utf-8")
