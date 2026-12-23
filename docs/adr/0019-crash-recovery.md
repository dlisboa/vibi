# ADR 0019: a panic saves the unsaved text to recovery files

## Context

The release profile has `panic = "abort"`. The panic hook restored the terminal, and then the process
ended. All unsaved text was lost. This happened: `o` on a line that ended in a multibyte char
panicked (fixed in `aa166d4`).

## Decision

- The panic hook writes each buffer with unsaved text to a recovery file, prints a report, and
  lets the process abort. The next open of the file offers the text, and `:recover` loads it.
- The hook runs before the abort, so `panic = "abort"` stays.
- The hook reads a copy of the text from the end of the last event, not the live `Editor`.
- vibi never writes the recovered text to the user's file without `:recover` and `:w`. The user can
  have changes that they did not want to save.
- `:recover` is the Vim name. `:recover!` deletes the file; Vim has no such command.
- We did not choose these options:
  - Ask in the panic hook what to do with each buffer. This needs working input in a process that
    failed, and nobody answers if the terminal is closed.
  - Catch the panic and continue. This needs `panic = "unwind"`. The release binary grows from
    14.65 MB to 15.06 MB (measured on `3c677d9`), over the limit of 15 MB. A panic in the render code
    can also occur again on each frame.
  - A swap file, as Vim has. It also covers `kill -9` and a power loss, but it writes to the disk
    while the user types. It can come later and use the same files and the same `:recover`.

## Consequences

- The changes of the event that panics are lost. For a macro, that is the full macro.
- A stack overflow, a fault in the C code of a grammar and `kill -9` do not run the hook. The text
  is lost.
- A recovery file stays until `:recover` and a save, or `:recover!`. vibi does not delete old files.
- A buffer without a path has no file to open again. The report gives the path of its recovery file.
- A panic in the recovery code aborts at once and leaves the terminal in raw mode. Thus that code
  returns errors and does not panic.
