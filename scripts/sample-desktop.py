#!/usr/bin/env python3
"""Sample OxiGram and optional helper processes without inspecting their data."""
import argparse
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time


def cpu_seconds(value):
    """Parse BSD or Linux ps CPU time: [[days-]hours:]minutes:seconds."""
    day, sep, clock = value.partition("-")
    seconds = float(day) * 86400 if sep else 0
    fields = (clock if sep else day).split(":")
    return seconds + sum(float(field) * 60**i for i, field in enumerate(reversed(fields)))


def sample(pid):
    if sys.platform == "linux":
        # ps truncates CPU time to seconds on Linux, which can hide idle CPU use.
        fields = Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()
        # The suffix starts at field 3 (state), after the process name.
        cpu = (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")
        rss_kib = int(fields[21]) * os.sysconf("SC_PAGE_SIZE") / 1024
        return time.monotonic(), rss_kib, cpu, fields[19]
    row = subprocess.check_output(
        ["ps", "-p", str(pid), "-o", "rss=", "-o", "time="], text=True
    ).split()
    if len(row) != 2:
        raise ValueError(f"cannot read RSS and CPU time from ps for PID {pid}")
    rss_kib, cpu = row
    return time.monotonic(), int(rss_kib), cpu_seconds(cpu), None


def sample_group(pids):
    readings = [sample(pid) for pid in pids]
    return (time.monotonic(), sum(row[1] for row in readings),
            tuple(row[2] for row in readings), tuple(row[3] for row in readings))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pid", type=int, help="PID of the GUI process, not its launcher")
    parser.add_argument("--include-pid", type=int, action="append", default=[],
                        help="also sample a helper PID (repeatable)")
    parser.add_argument("--seconds", type=int, default=50)
    args = parser.parse_args()
    pids = [args.pid, *args.include_pid]
    if min(pids) <= 0 or args.seconds <= 0:
        parser.error("PIDs and sample duration must be positive")
    if len(set(pids)) != len(pids):
        parser.error("each process must be listed only once")
    try:
        first = sample_group(pids)
        points = [first]
        for offset in range(1, args.seconds + 1):
            time.sleep(max(0, first[0] + offset - time.monotonic()))
            points.append(sample_group(pids))
        last = points[-1]
        if any(point[3] != first[3] for point in points) or any(
            current < initial for current, initial in zip(last[2], first[2], strict=True)
        ):
            raise ValueError("the process changed or reset its CPU time")
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        parser.exit(1, f"No complete measurement: {error}\n")
    rss = [point[1] * 1024 / 1_000_000 for point in points]
    elapsed = last[0] - first[0]
    cpu = 100 * (sum(last[2]) - sum(first[2])) / elapsed
    print(f"{elapsed:.1f} s | median RSS {statistics.median(rss):.2f} MB | "
          f"peak RSS {max(rss):.2f} MB | CPU {cpu:.2f}% of one core")


if __name__ == "__main__":
    main()
