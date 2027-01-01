"""Export the complete Inspector graph from TLC's DOT stream as JSON lines."""

from collections import defaultdict
import json
from pathlib import Path
import re
import sys

__all__ = []

_QUOTED = r'"(?:[^"\\]|\\.)*"'
_NODE = re.compile(rf'^(-?\d+) \[label=({_QUOTED})(?:,|\])')
_EDGE = re.compile(rf'^(-?\d+) -> (-?\d+) \[label=({_QUOTED})(?:,|\])')
_FIELDS = {"generation", "job", "worker", "slot", "unread", "rendered"}
_ACTIONS = {"Select", "StartRead", "AbortRead", "FinishRead", "Consume", "WaitClosed"}
_NO_REPLY = [0, "", ""]


def _decode_state(raw: str) -> dict:
    state = {}
    for assignment in json.loads(raw).splitlines():
        if not assignment.startswith("/\\ "):
            raise ValueError(f"Invalid Inspector state assignment {assignment!r}")
        field, value = assignment[3:].split(" = ", 1)
        if field in state:
            raise ValueError(f"Duplicate Inspector state field {field!r}")
        value = {"TRUE": "true", "FALSE": "false"}.get(value, value)
        state[field] = json.loads(value.replace("<<", "[").replace(">>", "]"))
    if state.keys() != _FIELDS:
        raise ValueError(f"Unexpected Inspector state fields {sorted(state)}")
    return state


def _decode_graph(source: Path) -> tuple[dict, list, str]:
    states = {}
    edges = []
    with source.open(encoding="utf-8") as graph:
        for line in graph:
            if edge := _EDGE.match(line):
                origin, destination, label = edge.groups()
                action = json.loads(label)
                if action not in _ACTIONS:
                    raise ValueError(f"Unrecognized Inspector transition {action!r}")
                edges.append((origin, destination, action))
            elif node := _NODE.match(line):
                node_id, label = node.groups()
                if node_id in states:
                    raise ValueError(f"Duplicate Inspector state {node_id}")
                states[node_id] = _decode_state(label)
            elif re.match(r"^-?\d+ ", line):
                raise ValueError(f"Unrecognized TLC graph record {line!r}")

    (root,) = (
        node_id for node_id, state in states.items() if state["generation"] == 0
    )
    if {action for _, _, action in edges} != _ACTIONS:
        raise ValueError("TLC did not reach every Inspector action")

    adjacency = defaultdict(list)
    for origin, destination, action in edges:
        if origin not in states or destination not in states:
            raise ValueError("TLC edge refers to an unknown state")
        adjacency[origin].append((action, destination))

    reachable = {root}
    pending = [root]
    while pending:
        for _, destination in adjacency[pending.pop()]:
            if destination not in reachable:
                reachable.add(destination)
                pending.append(destination)
    if reachable != states.keys():
        raise ValueError("TLC graph includes states disconnected from Init")

    return states, edges, root


def _check_witnesses(states: dict, edges: list, root: str) -> None:
    adjacency = defaultdict(list)
    for origin, destination, action in edges:
        adjacency[origin].append((action, destination))

    def traverse(origin: str, action: str, **attributes: object) -> str:
        for label, destination in adjacency[origin]:
            state = states[destination]
            if label == action and all(
                state[field] == expected for field, expected in attributes.items()
            ):
                return destination
        raise ValueError(f"Missing {action} witness from {states[origin]} to {attributes}")

    first = traverse(root, "Select", generation=1, job="A")
    pending = traverse(first, "StartRead", worker=[1, "A"])

    switch = traverse(pending, "Select", generation=2, job="B")
    aba = traverse(switch, "Select", generation=3, job="A")
    stale = traverse(aba, "FinishRead", slot=[1, "A", "ok"], unread=True)
    rejected = traverse(stale, "Consume", rendered=_NO_REPLY, unread=False)
    latest = traverse(rejected, "StartRead", worker=[3, "A"])
    delivered = traverse(latest, "FinishRead", slot=[3, "A", "ok"], unread=True)
    traverse(delivered, "Consume", rendered=[3, "A", "ok"], unread=False)

    buffered = traverse(pending, "FinishRead", slot=[1, "A", "ok"], unread=True)
    later = traverse(buffered, "StartRead", worker=[1, "A"], unread=True)
    overwritten = traverse(later, "FinishRead", slot=[1, "A", "error"], unread=True)
    traverse(overwritten, "Consume", rendered=[1, "A", "error"], unread=False)

    accepted = traverse(buffered, "Consume", rendered=[1, "A", "ok"], unread=False)
    pending_again = traverse(accepted, "StartRead", worker=[1, "A"])
    closed = traverse(pending_again, "Select", generation=2, job="", rendered=_NO_REPLY)
    late = traverse(closed, "FinishRead", slot=[1, "A", "ok"], unread=True)
    traverse(late, "Consume", rendered=_NO_REPLY, unread=False)
    reopened = traverse(late, "Select", generation=3, job="A", unread=True)
    traverse(reopened, "Consume", rendered=_NO_REPLY, unread=False)

    print("Reached inspector witnesses for A → B → A, receipt replacement, and close/reopen.")


def _export(source: Path, destination: Path) -> None:
    states, edges, root = _decode_graph(source)
    _check_witnesses(states, edges, root)
    with destination.open("w", encoding="utf-8") as records:
        for origin, target, action in edges:
            edge = {"action": action, "from": states[origin], "to": states[target]}
            print(json.dumps(edge, separators=(",", ":")), file=records)
    print(f"Exported {len(edges)} transitions over {len(states)} reachable Inspector states.")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("Usage: python3 -B trace.py INPUT.dot OUTPUT.ndjson")
    _export(Path(sys.argv[1]), Path(sys.argv[2]))
