#!/usr/bin/env python3
"""Create a synthetic Clippi database for repeatable UI measurements.

The database contains only generated text. Never point this at a real user
database, and never copy real clipboard contents into a fixture.
"""

from __future__ import annotations

import argparse
import json
import random
import sqlite3
from datetime import datetime, timedelta, timezone
from pathlib import Path

BASE_SCHEMA = """
CREATE TABLE IF NOT EXISTS clipboard_items (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    content_type TEXT NOT NULL DEFAULT 'text',
    full_text TEXT NOT NULL,
    content_hash INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    image_path TEXT NOT NULL DEFAULT '',
    rich_data TEXT NOT NULL DEFAULT '',
    file_data TEXT NOT NULL DEFAULT '',
    is_favorite INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT '',
    source_app_name TEXT NOT NULL DEFAULT '',
    source_app_icon TEXT NOT NULL DEFAULT '',
    image_width INTEGER NOT NULL DEFAULT 0,
    image_height INTEGER NOT NULL DEFAULT 0,
    size INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS idx_hash ON clipboard_items(content_hash);
CREATE INDEX IF NOT EXISTS idx_updated ON clipboard_items(updated_at DESC);
CREATE INDEX IF NOT EXISTS idx_created ON clipboard_items(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_content_type ON clipboard_items(content_type);

CREATE TABLE IF NOT EXISTS tags (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    uid TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL UNIQUE,
    color TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS item_tags (
    tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
    item_id INTEGER NOT NULL REFERENCES clipboard_items(id) ON DELETE CASCADE,
    used_at TEXT NOT NULL,
    PRIMARY KEY (tag_id, item_id)
);
CREATE INDEX IF NOT EXISTS idx_item_tags_item ON item_tags(item_id);
CREATE INDEX IF NOT EXISTS idx_item_tags_tag ON item_tags(tag_id);

CREATE TABLE IF NOT EXISTS deleted_items (
    content_hash INTEGER NOT NULL,
    deleted_at TEXT NOT NULL,
    device_name TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_del_items_hash ON deleted_items(content_hash);
CREATE INDEX IF NOT EXISTS idx_del_items_at ON deleted_items(deleted_at);
CREATE TABLE IF NOT EXISTS deleted_tags (
    uid TEXT NOT NULL DEFAULT '',
    name TEXT NOT NULL,
    deleted_at TEXT NOT NULL,
    device_name TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_del_tags_name ON deleted_tags(name);
CREATE INDEX IF NOT EXISTS idx_del_tags_at ON deleted_tags(deleted_at);
CREATE TABLE IF NOT EXISTS unfavorited_items (
    content_hash INTEGER NOT NULL,
    unfavorited_at TEXT NOT NULL,
    device_name TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_uf_items_hash ON unfavorited_items(content_hash);
CREATE INDEX IF NOT EXISTS idx_uf_items_at ON unfavorited_items(unfavorited_at);

CREATE TABLE IF NOT EXISTS stale_item_observations (
    item_id INTEGER PRIMARY KEY REFERENCES clipboard_items(id) ON DELETE CASCADE,
    content_hash INTEGER NOT NULL,
    item_updated_at TEXT NOT NULL,
    first_missing_at TEXT NOT NULL DEFAULT '',
    last_checked_at TEXT NOT NULL DEFAULT '',
    consecutive_missing_count INTEGER NOT NULL DEFAULT 0,
    last_status TEXT NOT NULL DEFAULT '',
    last_reason TEXT NOT NULL DEFAULT ''
);
"""

WORDS = (
    "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima "
    "mike november oscar papa quebec romeo sierra tango uniform victor whiskey "
    "xray yankee zulu baseline sample clipboard note entry history window"
).split()

APPS = (
    "Synthetic Editor",
    "Synthetic Browser",
    "Synthetic Terminal",
    "Synthetic Notes",
    "Synthetic Chat",
)

TAG_ROWS = (
    (1, "perf-tag-work", "PerfWork", ""),
    (2, "perf-tag-code", "PerfCode", ""),
    (3, "perf-tag-favorite", "PerfFavorite", ""),
)


def make_text(rng: random.Random, index: int, multiline: bool) -> str:
    words = [rng.choice(WORDS) for _ in range(rng.randint(6, 18))]
    line = f"[{index:06d}] " + " ".join(words)
    if not multiline:
        return line
    return "\n".join(line + f" / line {n}" for n in range(rng.randint(2, 4)))


def make_rich_data(rng: random.Random, text: str) -> str:
    html = f"<p>{text.replace(chr(10), '</p><p>')}</p>"
    rtf_body = text.replace("\\", "\\\\").replace("{", "\\{").replace("}", "\\}")
    rtf = "{\\rtf1\\ansi " + rtf_body.replace("\n", "\\par ") + "}"
    return json.dumps({"html": html, "rtf": rtf, "has_links": False}, ensure_ascii=False)


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--db", required=True, help="SQLite file to create")
    parser.add_argument("--rows", type=int, default=10_000)
    parser.add_argument("--seed", type=int, default=20261227)
    args = parser.parse_args()

    if args.rows < 1:
        raise SystemExit("--rows must be positive")

    path = Path(args.db)
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        path.unlink()

    rng = random.Random(args.seed)
    conn = sqlite3.connect(path)
    try:
        conn.executescript(BASE_SCHEMA)
        # The app runs all schema migrations on open; this fixture starts at
        # the original base schema so the real migration path is exercised.
        conn.execute("PRAGMA user_version = 0")
        conn.executemany(
            "INSERT INTO tags (id, uid, name, color, updated_at) VALUES (?, ?, ?, ?, ?)",
            [(tag_id, uid, name, color, "2026-12-01T00:00:00+00:00")
             for tag_id, uid, name, color in TAG_ROWS],
        )

        base = datetime(2026, 12, 1, 12, 0, 0, tzinfo=timezone.utc)
        seen_hashes: set[int] = set()
        items: list[tuple] = []
        links: list[tuple] = []

        for index in range(args.rows):
            while True:
                content_hash = rng.getrandbits(62) + 1
                if content_hash not in seen_hashes:
                    seen_hashes.add(content_hash)
                    break

            rich = index % 33 == 0
            multiline = index % 5 == 0
            text = make_text(rng, index, multiline)
            rich_data = make_rich_data(rng, text) if rich else ""
            content_type = "rich_text" if rich else "plain_text"
            stamp = (base - timedelta(seconds=index * 37)).isoformat()
            favorite = 1 if index % 23 == 0 else 0
            note = f"synthetic note {index}" if index % 31 == 0 else ""
            app = APPS[index % len(APPS)]
            items.append((
                content_type,
                text,
                content_hash,
                stamp,
                stamp,
                "",
                rich_data,
                "",
                favorite,
                note,
                app,
                "",
                0,
                0,
                len(text.encode("utf-8")),
            ))
            if index % 5 == 0:
                links.append((1 + (index % 3), index + 1, stamp))

        conn.executemany(
            """INSERT INTO clipboard_items (
                   content_type, full_text, content_hash, created_at, updated_at,
                   image_path, rich_data, file_data, is_favorite, note,
                   source_app_name, source_app_icon, image_width, image_height, size
               ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)""",
            items,
        )
        conn.executemany(
            "INSERT INTO item_tags (tag_id, item_id, used_at) VALUES (?, ?, ?)",
            links,
        )
        conn.commit()
    finally:
        conn.close()

    print(json.dumps({
        "db": str(path),
        "rows": args.rows,
        "seed": args.seed,
        "bytes": path.stat().st_size,
    }, ensure_ascii=False))


if __name__ == "__main__":
    main()
