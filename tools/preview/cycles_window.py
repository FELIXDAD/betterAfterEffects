"""Probe the rendered scene in an isolated 1440x900 preview-tour window.

Start better with a clean BAE_HOME, BETTER_TOUR and the component next to it.
Open the 3D file and run this script with those variables inherited. No desktop input is sent.
"""

from pathlib import Path
import time

from transfer_window import EVENT, inspect, send


def capture(name):
    result = EVENT.with_suffix(".capture.png")
    result.unlink(missing_ok=True)
    send("capture")
    for _ in range(100):
        if result.exists():
            assert result.stat().st_size > 8192, "empty viewport"
            return result.replace(EVENT.with_name(name + ".png"))
        time.sleep(0.1)
    raise RuntimeError(f"No screenshot for {name}")


def wait_for_render(timeout=90):
    until = time.monotonic() + timeout
    seen = []
    while time.monotonic() < until:
        state = inspect()
        for label, _, _ in state["labels"]:
            if label.startswith("Cycles · ") and label not in seen:
                seen.append(label)
            if label.startswith(("Cycles · OPTIX", "Cycles · METAL", "Cycles · CPU", "Cycles · CUDA")):
                print(seen, flush=True)
                return state
        time.sleep(0.15)
    raise RuntimeError(f"No Cycles frame in viewport: {seen}")


def view():
    state = wait_for_render()
    assert state["workspace"] == "blend"
    before = capture("cycles-before")
    send("move 670 365")
    send("middle-down 670 365")
    try:
        send("move 728 341")
        send("move 777 351")
    finally:
        send("middle-up 777 351")
    wait_for_render()
    time.sleep(2)
    return before, capture("cycles-orbit")


if __name__ == "__main__":
    print(*view())
