import csv
import hashlib
import shutil
import subprocess

from measure import APPS, REPO, WORK, app

with open("artifacts.csv", "w", newline="") as f:
    out = csv.writer(f, lineterminator="\n")
    out.writerow(
        [
            "version",
            "bundle_bytes",
            "binary_bytes",
            "strip_x_bytes",
            "normal_packages",
            "sha256",
        ]
    )
    for version, (tool, _, _) in APPS.items():
        binary = app(version)
        copy = WORK / (tool + "-size")
        shutil.copyfile(binary, copy)
        subprocess.run(["strip", "-x", copy], check=True)
        packages = subprocess.check_output(
            [
                "cargo",
                "tree",
                "--locked",
                "-e",
                "normal",
                "--prefix",
                "none",
                "--format",
                "{p}",
            ],
            cwd=REPO / tool,
            text=True,
        ).splitlines()
        names = {line.removesuffix(" (*)") for line in packages}
        size = sum(
            p.stat().st_size for p in binary.parents[2].rglob("*") if p.is_file()
        )
        out.writerow(
            [
                version,
                size,
                binary.stat().st_size,
                copy.stat().st_size,
                len(names),
                hashlib.sha256(binary.read_bytes()).hexdigest(),
            ]
        )
