# MCPFS configuration

MCPFS reads `MCPFS_ROOTS` at startup. It is a list of allowed workspace directories using the platform's native path-list separator (`;` on Windows, `:` on Unix). If unset, the current working directory is the only allowed root.

All tool paths are relative to a workspace root. `root_index` selects a configured root and defaults to `0`. Parent traversal (`..`), absolute paths, and symlink-resolved paths outside the selected root are rejected.

Default limits:
- Read: 2 MiB per file
- Write: 2 MiB per operation
- Search: 200 results

Destructive operations (`delete_file`, `move_path`) require `allow_destructive: true`. They accept `dry_run: true` to preview the operation.

The server writes protocol responses only to stdout. Diagnostics go to stderr.
