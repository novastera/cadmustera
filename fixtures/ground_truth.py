"""Scores PDF to Markdown against documents whose correct Markdown is known.

Uses the 200 hand-checked documents of opendataloader-bench (Apache-2.0, 36 MB) and its evaluator:

    git clone --depth 1 https://github.com/opendataloader-project/opendataloader-bench <dir>
    pip install apted rapidfuzz beautifulsoup4 lxml          # Python 3.13+
    cargo build --release -p cadmustera --features cli
    python fixtures/ground_truth.py <dir>
    python fixtures/ground_truth.py <dir> other-tool "other-tool {input} -o {output}"

order = reading order, tables = table structure, headings = heading structure, words = share of
the words found, code = share of code lines found with their indentation; 1 is best.
known_source.py makes a second set for the same command, from documents nobody tuned on.
"""
import json
import os
import shlex
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from accuracy import words

ROOT = Path(__file__).resolve().parent.parent
OURS = f'"{(ROOT / "target/release/cadmustera").as_posix()}" extract {{input}} --format markdown -o {{output}}'


def code_lines(markdown):
    lines, inside = [], False
    for line in markdown.splitlines():
        if line.startswith("```"):
            inside = not inside
        elif inside and line.strip():
            lines.append(line.rstrip())
    return lines


def found(want, got):
    """Share of `want` in `got`, or nothing if there is nothing to find."""
    return [sum((Counter(want) & Counter(got)).values()) / len(want)] if want else []


def main(bench, name="cadmustera", command=OURS):
    bench = Path(bench).resolve()
    out = bench / "prediction" / name / "markdown"
    out.mkdir(parents=True, exist_ok=True)

    def convert(pdf):
        target = out / f"{pdf.stem}.md"
        target.unlink(missing_ok=True)
        args = [a.format(input=pdf, output=target) for a in shlex.split(command)]
        return subprocess.run(args, capture_output=True, timeout=60).returncode

    with ThreadPoolExecutor(max(1, (os.cpu_count() or 2) // 2)) as pool:
        failed = sum(map(bool, pool.map(convert, sorted((bench / "pdfs").glob("*.pdf")))))
    evaluator = [sys.executable, "src/evaluator.py", "--engine", name, "--log-level", "ERROR"]
    subprocess.run(evaluator, cwd=bench, check=True, capture_output=True)
    score = json.loads((out.parent / "evaluation.json").read_text("utf8"))["metrics"]["score"]
    shares = {"words": [], "code": []}
    for truth in (bench / "ground-truth/markdown").glob("*.md"):
        want, file = truth.read_text("utf8"), out / truth.name
        got = file.read_text("utf8") if file.exists() else ""
        shares["words"] += found(words(want), words(got))
        shares["code"] += found(code_lines(want), code_lines(got))
    names = {"overall_mean": "overall", "nid_mean": "order", "teds_mean": "tables", "mhs_mean": "headings"}
    print(name, *(f"{label} {score[key]:.3f}" for key, label in names.items()),
          *(f"{label} {sum(values) / len(values):.3f}" for label, values in shares.items() if values), f"failed {failed}")


if __name__ == "__main__":
    if len(sys.argv) not in (2, 4):
        sys.exit(__doc__)
    main(*sys.argv[1:])
