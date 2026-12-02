#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.11"
# dependencies = ["sentence-transformers==5.1.2", "numpy==2.3.4", "torch==2.9.1"]
#
# [[tool.uv.index]]
# name = "pytorch-cpu"
# url = "https://download.pytorch.org/whl/cpu"
# explicit = true
#
# [tool.uv.sources]
# torch = { index = "pytorch-cpu" }
# ///
"""Computes the "Similar" verses: each verse's nearest verses by meaning, with a sentence model.

    bible-rs similar export -t kr38 > kr38.jsonl
    uv run scripts/similar-verses.py kr38.jsonl similar.tsv [--model NAME] [--top 20]
    bible-rs similar import similar.tsv

Input: one {"key", "ref", "text"} per verse (`key` is bible-core's VerseRef key, KJV numbering).
`--model` is a key of `MODELS`, which pins each model's revision, records its licence and gives
the task prefix put before every verse. Output: `# model: name@revision` and `# translation:`
lines, then `from_key<TAB>to_key<TAB>score` rows, the
`--top` nearest verses of each (cosine similarity of normalized embeddings, itself left out).
Runs on the CPU; the model downloads into the usual Hugging Face cache. Only export a
public-domain text: the result is derived from it.
"""

import argparse
import json
import sys
import time
from pathlib import Path
from typing import NamedTuple


class ModelSpec(NamedTuple):
    revision: str  # Hugging Face commit, so the bundled pack can be rebuilt
    licence: str  # SPDX id, read on the model card at that revision
    prefix: str = ""  # task prefix the model card asks for, put before every verse
    trust_remote_code: bool = False


# Only models whose licence allows redistributing derived data (spec §4).
MODELS: dict[str, ModelSpec] = {
    "sentence-transformers/paraphrase-multilingual-mpnet-base-v2": ModelSpec(
        "4328cf26390c98c5e3c738b4460a05b95f4911f5", "Apache-2.0"
    ),
    "BAAI/bge-m3": ModelSpec("5617a9f61b028005a4858fdac845db406aefb181", "MIT"),
    # Card: 'Use "query: " prefix for symmetric tasks such as semantic similarity'.
    "intfloat/multilingual-e5-large": ModelSpec("3d7cfbdacd47fdda877c5cd8a79fbcc4f2a574f3", "MIT", "query: "),
    "sentence-transformers/all-mpnet-base-v2": ModelSpec("e8c3b32edf5434bc2275fc9bab85f82640a19130", "Apache-2.0"),
    "BAAI/bge-large-en-v1.5": ModelSpec("d4aa6901d3a41ba39fb536a557fa166f842b0e09", "MIT"),
    "mixedbread-ai/mxbai-embed-large-v1": ModelSpec("b33106f585b9ce46904ad7443a3b52b7a63e231c", "Apache-2.0"),
}
DEFAULT_MODEL = "sentence-transformers/paraphrase-multilingual-mpnet-base-v2"


def model_spec(name: str) -> ModelSpec:
    try:
        return MODELS[name]
    except KeyError:
        raise KeyError(f"unknown model {name!r}; choose one of: {', '.join(MODELS)}") from None


def model_id(name: str) -> str:
    return f"{name}@{model_spec(name).revision}"


def texts_for(spec: ModelSpec, rows: list[dict]) -> list[str]:
    return [spec.prefix + r["text"] for r in rows]


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    ap = argparse.ArgumentParser()
    ap.add_argument("verses", type=Path)
    ap.add_argument("out", type=Path)
    ap.add_argument("--model", default=DEFAULT_MODEL, choices=MODELS, metavar="NAME",
                    help=f"one of: {', '.join(MODELS)} (default: %(default)s)")
    ap.add_argument("--translation", default=None, help="id recorded in the output (default: from the file name)")
    ap.add_argument("--top", type=int, default=20)
    ap.add_argument("--block", type=int, default=2048)
    return ap.parse_args(argv)


def main() -> None:
    args = parse_args()
    import numpy as np
    from sentence_transformers import SentenceTransformer

    spec = model_spec(args.model)
    rows = [json.loads(line) for line in args.verses.read_text(encoding="utf-8").splitlines() if line.strip()]
    rows = [r for r in rows if r["text"].strip()]
    keys = np.array([r["key"] for r in rows], dtype=np.uint32)
    translation = args.translation or args.verses.stem.split(".")[0]
    mid = model_id(args.model)
    print(f"{len(rows)} verses; embedding with {mid}", file=sys.stderr)

    start = time.time()
    model = SentenceTransformer(
        args.model, revision=spec.revision, device="cpu", trust_remote_code=spec.trust_remote_code
    )
    emb = model.encode(
        texts_for(spec, rows), batch_size=64, normalize_embeddings=True, show_progress_bar=True,
        convert_to_numpy=True,
    ).astype(np.float32)
    print(f"embedded in {time.time() - start:.0f} s", file=sys.stderr)

    k = args.top
    tmp = args.out.with_suffix(".tmp")
    with tmp.open("w", encoding="utf-8") as out:
        out.write(f"# model: {mid}\n# translation: {translation}\n")
        for lo in range(0, len(rows), args.block):
            sims = emb[lo : lo + args.block] @ emb.T
            sims[np.arange(sims.shape[0]), np.arange(lo, lo + sims.shape[0])] = -np.inf
            top = np.argpartition(-sims, k, axis=1)[:, :k]
            for i, cand in enumerate(top):
                cand = cand[np.argsort(-sims[i, cand])]
                for j in cand:
                    out.write(f"{keys[lo + i]}\t{keys[j]}\t{sims[i, j]:.4f}\n")
    tmp.replace(args.out)
    print(f"wrote {args.out} in {time.time() - start:.0f} s", file=sys.stderr)


if __name__ == "__main__":
    main()
