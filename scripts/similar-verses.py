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
    uv run scripts/similar-verses.py kr38.jsonl similar.tsv [--model NAME [--revision SHA]] [--top 20]
    bible-rs similar import similar.tsv

Input: one {"key", "ref", "text"} per verse (`key` is bible-core's VerseRef key, KJV numbering).
Output: `# model:` (`name@revision` when pinned) and `# translation:` lines, then
`from_key<TAB>to_key<TAB>score` rows, the
`--top` nearest verses of each (cosine similarity of normalized embeddings, itself left out).
Runs on the CPU; the model downloads into the usual Hugging Face cache. Only export a
public-domain text: the result is derived from it.
"""

import argparse
import json
import sys
import time
from pathlib import Path

import numpy as np
from sentence_transformers import SentenceTransformer

# Apache-2.0, multilingual (Finnish included); pinned so the bundled pack can be rebuilt.
MODEL = "sentence-transformers/paraphrase-multilingual-mpnet-base-v2"
REVISION = "4328cf26390c98c5e3c738b4460a05b95f4911f5"


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("verses", type=Path)
    ap.add_argument("out", type=Path)
    ap.add_argument("--model", default=MODEL)
    ap.add_argument("--revision", default=None, help="model commit (default: the pinned one for the default model)")
    ap.add_argument("--translation", default=None, help="id recorded in the output (default: from the file name)")
    ap.add_argument("--top", type=int, default=20)
    ap.add_argument("--block", type=int, default=2048)
    args = ap.parse_args()

    rows = [json.loads(line) for line in args.verses.read_text(encoding="utf-8").splitlines() if line.strip()]
    rows = [r for r in rows if r["text"].strip()]
    keys = np.array([r["key"] for r in rows], dtype=np.uint32)
    translation = args.translation or args.verses.stem.split(".")[0]
    revision = args.revision or (REVISION if args.model == MODEL else None)
    model_id = f"{args.model}@{revision}" if revision else args.model
    print(f"{len(rows)} verses; embedding with {model_id}", file=sys.stderr)

    start = time.time()
    model = SentenceTransformer(args.model, revision=revision, device="cpu")
    emb = model.encode(
        [r["text"] for r in rows], batch_size=64, normalize_embeddings=True, show_progress_bar=True,
        convert_to_numpy=True,
    ).astype(np.float32)
    print(f"embedded in {time.time() - start:.0f} s", file=sys.stderr)

    k = args.top
    tmp = args.out.with_suffix(".tmp")
    with tmp.open("w", encoding="utf-8") as out:
        out.write(f"# model: {model_id}\n# translation: {translation}\n")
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
