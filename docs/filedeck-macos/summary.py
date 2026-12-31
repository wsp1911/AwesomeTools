"""Validate a full run. Print the median and range of each measurement."""

import csv
import statistics
import sys
from collections import defaultdict
from pathlib import Path

from workload import APPS, SCENES


def summarize(path, scenes):
    data = defaultdict(list)
    with path.open() as stream:
        reader = csv.DictReader(stream)
        for row in reader:
            data[row["scene"], row["version"]].append(row)
        fields = reader.fieldnames[3:]
    assert set(data) == {(scene, version) for scene in scenes for version in APPS}
    for (scene, version), rows in data.items():
        assert sorted(r["round"] for r in rows) == list("1234"), (scene, version)
        for row in rows:
            if "inactive" in row:
                assert row["inactive"] == "0"
                assert float(row["loaded_ms"]) >= float(row["render_ms"]) > 0
                if scene not in ("copy", "preview", "search"):
                    assert row["steps"] == row["observed"] == "180"
                    indices = ("0", "0") if scene == "small" else ("12", "192")
                    assert (row["first_index"], row["last_index"]) == indices
    for scene in scenes:
        for field in fields:
            series = [[r[field] for r in data[scene, version]] for version in APPS]
            if not any(any(s) for s in series):
                continue
            print(f"{path.stem:10} {scene:9} {field:18}", end="")
            for name, values in zip(APPS, series):
                ns = list(map(float, values))
                print(
                    f"  {name} {statistics.median(ns):.3f} [{min(ns):.3f}, {max(ns):.3f}]",
                    end="",
                )
            print()


if __name__ == "__main__":
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).parent
    summarize(
        folder / "native.csv", ("small", "medium", "large", "quad", "icons", "preview")
    )
    summarize(folder / "foreground.csv", ("small", "large"))
    summarize(folder / "action.csv", SCENES)
