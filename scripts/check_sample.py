"""Check that a `slothbar-cli sample` file holds plausible measurements from this computer."""

import json
import sys


def available(reading, what):
    if "available" not in reading:
        sys.exit(f"{what} is unavailable: {reading}")
    return reading["available"]


with open(sys.argv[1], encoding="utf-8") as file:
    sample = json.load(file)

cpu = available(sample["cpu"]["reading"], "cpu")
memory = available(sample["memory"]["reading"], "memory")
network = available(sample["network"]["reading"], "network")
utilization = available(cpu["utilization"], "cpu utilization")

assert 0 <= utilization <= 100, utilization
assert cpu["logical"], "no logical processors"
assert 0 < memory["used"] < memory["total"], memory
assert memory["used"] + memory["available"] == memory["total"], memory
assert network["interfaces"], "no network interfaces"
assert any("delta" in item["received"] for item in network["interfaces"]), "nothing was counted"
print(
    f"CPU {utilization:.1f}% of {len(cpu['logical'])} logical processors, "
    f"{memory['used'] / memory['total']:.0%} of {memory['total'] / 1e9:.1f} GB in use, "
    f"{network['selection']['explanation']}"
)
