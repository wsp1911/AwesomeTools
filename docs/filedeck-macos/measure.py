"""Run from a new scratch directory, after preparing the fixtures."""

import csv
import ctypes as ct
import json
import os
import signal
import statistics as st
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from workload import APPS, COUNTS, SCENES, setup

DOC = Path(__file__).resolve().parent
REPO = DOC.parent.parent
WORK = Path.cwd()
MIB = 2**20
now = time.monotonic
probe = ct.CDLL(str(WORK / "probe.dylib"))
probe.tick_ns.restype = ct.c_double
TICK = probe.tick_ns()
fields = (ct.c_uint64 * 5)()
dims = (ct.c_double * 2)()


def sample(pid):
    if not probe.counters(pid, fields):
        raise RuntimeError(f"{pid} exited during sampling")
    cpu, energy, mem, peak, instr = fields
    return now(), cpu * TICK / 1e6, energy / 1e6, mem / MIB, peak / MIB, instr / 1e6


def app(version, native=True):
    tool, bundle, _ = APPS[version]
    if native:
        return REPO / tool / "target" / (bundle + ".app") / "Contents/MacOS" / tool
    return WORK / tool / "target" / (bundle + ".app") / "Contents/MacOS" / tool


def native(p, start, scene, config):
    limit = start + 12
    while not probe.visible(p.pid, dims):
        if now() > limit or p.poll() is not None:
            raise RuntimeError("no window")
        time.sleep(0.004)
    visible = (now() - start) * 1000
    points = []
    while now() - start < 3.7:
        points.append(sample(p.pid))
        time.sleep(0.01)
    # Subtract cumulative counters over the same fixed idle interval.
    steady = [v for v in points if v[0] - start >= 1.7]
    a, b = steady[0], steady[-1]
    elapsed = b[0] - a[0]
    if scene == "preview":
        assert (
            json.loads(config.read_text())["panes"][0]["tabs"][0]["preview"]
            == "test.png"
        )
    return dict(
        width=dims[0],
        height=dims[1],
        window_ms=visible,
        first_cpu_ms=a[1],
        idle_mib=st.median(x[3] for x in steady),
        peak_mib=b[4],
        idle_cpu_pct=(b[1] - a[1]) / elapsed / 10,
        idle_mw=(b[2] - a[2]) / elapsed,
        samples=len(steady),
    )


def action(p, start_ns, scene, config, home):
    deadline = now() + 20
    while not (home / "done").exists():
        if p.poll() is not None or now() > deadline:
            raise RuntimeError(f"failed to complete {scene}: {p.poll()}")
        time.sleep(0.025)
    lines = (home / "done").read_text().splitlines()
    marks = {}
    steps = []
    for line in lines:
        name, *data = line.split(",")
        v = list(map(int, data))
        if name == "step":
            steps.append(v)
        else:
            marks[name] = v

    def delta(a, b, index=0):
        return (marks[b][index] - marks[a][index]) / 1e6

    first = marks["render"]
    ready = marks["loaded"]
    row = dict(
        inactive=marks["inactive"][0],
        render_ms=(first[0] - start_ns) / 1e6,
        loaded_ms=(ready[0] - start_ns) / 1e6,
        load_cpu_ms=ready[1] * TICK / 1e6,
        load_mj=ready[2] / 1e6,
        settled_mib=marks["settled"][3] / MIB,
    )
    if "sorted" in marks:
        row.update(
            sort_ms=delta("settled", "sorted"),
            reload_ms=delta("sorted", "reloaded"),
            watch_ms=delta("reloaded", "changed"),
        )
    if "decoded" in marks:
        row.update(
            decode_ms=delta("loaded", "decoded"),
            preview_ms=(marks["decoded"][0] - start_ns) / 1e6,
        )
    if "found" in marks:
        row.update(
            first_hit_ms=delta("settled", "hit"),
            search_ms=delta("settled", "found"),
            search_cpu_ms=delta("settled", "found", 1) * TICK,
        )
    if "copied" in marks:
        row.update(
            copy_ms=delta("settled", "copied"),
            copy_cpu_ms=delta("settled", "copied", 1) * TICK,
        )
        payload = bytes(range(256)) * 1024
        assert len(list((home / "out").iterdir())) == 256
        assert all(
            (home / "out" / f"{i:03}.bin").read_bytes() == payload for i in range(256)
        )
    if steps:
        intervals = [(b[0] - a[0]) / 1e6 for a, b in zip(steps, steps[1:])]
        changes = sum(a[1] != b[1] for a, b in zip(steps, steps[1:]))
        n = len(intervals)
        assert n == changes == 180, (scene, n, changes)
        assert not row["inactive"], "Window lost focus during the trace"
        if scene != "small":
            assert (steps[0][1], steps[-1][1]) == (12, 192)
        ms = delta("begin", "end")
        cpu = delta("begin", "end", 1) * TICK
        energy = delta("begin", "end", 2)
        row.update(
            steps=n,
            observed=changes,
            first_index=steps[0][1],
            last_index=steps[-1][1],
            total_ms=ms,
            hz=n * 1000 / ms,
            p50_ms=st.median(intervals),
            p95_ms=sorted(intervals)[int(0.95 * n) - 1],
            slow_pct=100 * sum(d > 1000 / 60 for d in intervals) / n,
            cpu_pct=100 * cpu / ms,
            cpu_per_step_ms=cpu / n,
            mw=1000 * energy / ms,
            mj_per_step=energy / n,
            end_mib=marks["end"][3] / MIB,
            peak_mib=marks["end"][4] / MIB,
        )
    return row


ACTION_FIELDS = """inactive render_ms loaded_ms load_cpu_ms load_mj settled_mib sort_ms reload_ms watch_ms
decode_ms preview_ms first_hit_ms search_ms search_cpu_ms copy_ms copy_cpu_ms steps observed first_index
last_index total_ms hz p50_ms p95_ms slow_pct cpu_pct cpu_per_step_ms mw mj_per_step end_mib peak_mib""".split()


class Launched:
    def __init__(self, path, home, scene):
        self.path = path.resolve()
        result = subprocess.check_output(
            [WORK / "launch", path.parents[2], home, scene, str(COUNTS[scene])],
            timeout=12,
        )
        self.pid, self.start_ns = map(int, result.split())

    def poll(self):
        buf = ct.create_string_buffer(4096)
        if not probe.proc_pidpath(self.pid, buf, len(buf)):
            return 0
        return None if Path(os.fsdecode(buf.value)).resolve() == self.path else 0

    def terminate(self):
        if self.poll() is None:
            os.kill(self.pid, signal.SIGTERM)

    def kill(self):
        if self.poll() is None:
            os.kill(self.pid, signal.SIGKILL)

    def wait(self, timeout=3):
        end = now() + timeout
        while self.poll() is None:
            if now() > end:
                raise subprocess.TimeoutExpired(str(self.path), timeout)
            time.sleep(0.01)


def run(method, version, scene):
    plain = method != "action"
    with tempfile.TemporaryDirectory(dir=WORK) as tmp:
        home = Path(tmp)
        config = setup(WORK, version, scene, home)
        env = dict(os.environ, HOME=tmp, FD_CASE=scene, FD_N=str(COUNTS[scene]))
        path = app(version, plain)
        with (home / "log").open("w") as f:
            start = now()
            if method == "native":
                p = subprocess.Popen([path], env=env, cwd=home, stdout=f, stderr=f)
            else:
                p = Launched(path, home, scene)
                start_ns = p.start_ns
                start = now() - (time.time_ns() - start_ns) / 1e9
            try:
                if plain:
                    return native(p, start, scene, config)
                return action(p, start_ns, scene, config, home)
            except Exception:
                print((home / "log").read_text()[-1400:], file=sys.stderr)
                raise
            finally:
                if p.poll() is None:
                    p.terminate()
                    try:
                        p.wait(timeout=3)
                    except subprocess.TimeoutExpired:
                        p.kill()
                        p.wait()
                if not plain:
                    (WORK / "data" / SCENES[scene][0] / "watch-probe.tmp").unlink(
                        missing_ok=True
                    )


def main():
    assert (WORK / "complete").is_file()
    method, first, end, *scenes = sys.argv[1:]
    assert method in ("native", "foreground", "action")
    for r in range(int(first), int(end) + 1):
        for j, scene in enumerate(scenes):
            order = list(APPS)
            if (r + j) % 2:
                order.reverse()
            for version in order:
                row = run(method, version, scene)
                print(r, version, scene, row, flush=True)
                if r:
                    path = WORK / (method + ".csv")
                    values = dict(round=r, version=version, scene=scene)
                    if method == "action":
                        values.update(dict.fromkeys(ACTION_FIELDS))
                    values.update(row)
                    with path.open("a", newline="") as f:
                        out = csv.DictWriter(f, fieldnames=values, lineterminator="\n")
                        if not f.tell():
                            out.writeheader()
                        out.writerow(
                            {
                                k: round(v, 4) if isinstance(v, float) else v
                                for k, v in values.items()
                            }
                        )
                time.sleep(0.12)


if __name__ == "__main__":
    main()
