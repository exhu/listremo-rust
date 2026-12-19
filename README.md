# listremo-rust

Rust rewrite of `listremo` and `listremo-thumb` with full compatibility for:

- **SQLite schemas**: `listremo.db` (schema version `4`) and `thumbs.db`
  (schema version `1`), including WAL pragmas, foreign keys, indexes, CHECK
  constraints, `sync_locks`, `root_ignores`, stepwise migrations, and
  `VACUUM INTO` backups.
- **System `libsqlite3`**: links dynamically against the system SQLite library
  via `rusqlite` (no bundled SQLite).
- **SHA-256 & Merkle directory hashing**: empty files and empty directories
  hash to `"0"`; directory hashes sort children in UTF-8 byte order and hash
  `("D:" | "F:") + name + ":" + sha256 + "\n"`.
- **Output formats**: `console` (ANSI colorized), RFC 4180 `csv`, and
  standalone `html` with embedded CSS/JS and optional lazy `_img/` thumbnail
  export.
- **Thumbnailer (`listremo-thumb`)**: `generate`, `delete`, `prune`, `status`,
  `export`, and `migrate` via external `ffmpeg`/`ffprobe` workers, supporting
  `db`, `dir`, and `mixed` storage modes and `webp`, `jpeg`, `png`, and `jxl`.

## Build & Test

```bash
cargo build --release
cargo test
```

Binaries are produced at:
- `target/release/listremo`
- `target/release/listremo-thumb`

## CLI Differences from the D Version (`clap`)

The Rust rewrite uses idiomatic `clap` derive parsing for simplicity and
maintainability. The following minor differences exist compared to the D
`std.getopt` parser:

- Global options (`--db`, `--format`, `--csv`, `--html`, `-o/--output`,
  `--thumbs-db`, `--thumb-size`, `--thumb-format`, `--thumbs-data-dir`,
  `--color`, `--full-hash`, `--busy-timeout`) are accepted both before **and**
  after subcommands.
- Standard `clap` `--help` / `-h` and `--version` / `-V` formatting is used
  instead of the custom usage banner.
- `clap` strictly validates enum flags (`--format`, `--color`, `--type`,
  `--sort`) and unknown options, returning exit code `2` on argument parse
  errors (whereas the D version returned `1`).
