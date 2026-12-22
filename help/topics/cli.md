---
tags: vibi -O -o --version --keytest --health --headless --startuptime
tags: --size --keys --print-screen --print-text
---
# The vibi command

    vibi [FILE ...]

Edit each FILE. Each file opens as a buffer (|buffers|), in the order
given, and the window shows the first one. A file that does not exist
opens as a new buffer. If a file cannot be read, the error shows, but
the other files open. The files are the argument list (|:args|).

    vibi -O FILE ...
    vibi -o FILE ...

Open one window for each FILE: `-O` puts the windows side by side, left
to right; `-o` puts them one above the other, top to bottom. The windows
have equal sizes, and the first window has the focus. With one FILE,
`-O` and `-o` do nothing more than `vibi FILE`.

    vibi --version

Print the version.

    vibi --health

List the tree-sitter grammar packs (|:grammar|) and the language servers:
whether each program is on `PATH`, its languages, and the server root for
the current directory (|lsp|).

    vibi --keytest

Print each key that vibi decodes, until `q`. Use it to check what your
terminal sends for a key.

    vibi --headless [--size WxH] [--keys KEYS] [--print-screen]
                   [--print-text] [-O | -o] [FILE ...]

Run without a terminal, for scripts and tests: send KEYS (in key notation,
|notation|) to a screen of WxH cells (default 80x24), then print the
screen, the text of the buffer, or both. The exit status is 1 if the last
message is an error.

Example: `vibi --headless --keys 'ddp:wq<CR>' notes.txt` swaps two lines.

    vibi --startuptime FILE [FILE ...]

Write a log of the startup to FILE. Each line has the time since vibi
started, the time since the line before, and what finished: the config,
the file read, each syntax grammar, the terminal steps, the language
server, and `ready`. The header gives the load time: from the start to
the first frame with the file and its syntax colors, when vibi takes keys.
vibi writes FILE at that frame and again at exit, so the second version
also has the later steps. The flag works with any other mode, in any
position.

    # loaded: 14.500 ms (first frame drawn with the file and its ...
        0.000     0.000  vibi starts
        0.662     0.301  syntax: rust grammar loaded
       13.640    12.978  syntax: rust query compiled

## Environment

    VIBI_GRAMMARS_DIR=/path/to/grammars

Override the directory where vibi loads and installs runtime tree-sitter
grammar packs (default `~/Library/Application Support/vibi/grammars`).

    VIBI_BACKGROUND=1e1e2e

The terminal background, for a terminal that cannot tell vibi (tmux
without passthrough). vibi then picks the dark or light theme from it.

    COLORTERM=truecolor

The terminal shows 24-bit color. Without it, vibi uses the 256 colors.
