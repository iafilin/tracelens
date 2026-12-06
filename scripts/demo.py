#!/usr/bin/env python3
"""Build a real recorded delivery review with three editable experiments."""
import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CLI = ROOT / "target/release/tracelens"


def cli(*args):
    return json.loads(subprocess.check_output([str(CLI), *args], cwd=ROOT, text=True))


base = cli("run", "delivery", "--input", '{"subtotal":510000}')
trace = cli("show", base["id"])
branch = next(event for event in trace["events"] if event["location"]["branch"])
cli("note", base["id"], "--event", str(branch["id"]), "--kind", "observation",
    "--text", "При сумме 5 100 ₽ выполнение проходит по ветке бесплатной доставки. Нажмите на событие, чтобы проверить условие и выбранный переход.")
cli("note", base["id"], "--event", str(branch["id"]), "--kind", "interpretation",
    "--text", "По бизнес-правилу доставка бесплатна от 5 000 ₽. Условие использует строгое сравнение >. Эксперимент ровно на пороге позволит проверить этот случай.")
for subtotal, title in [(499900, "4 999 ₽ · ниже порога"), (500000, "5 000 ₽ · на пороге"), (500100, "5 001 ₽ · выше порога")]:
    shipping = 0 if subtotal >= 500000 else 30000
    cli("action", base["id"], "--title", title, "--input", json.dumps({"subtotal": subtotal}),
        "--expected", json.dumps({"subtotal": subtotal, "shipping": shipping, "total": subtotal + shipping}))
print(json.dumps(cli("open", base["id"]), ensure_ascii=False))
