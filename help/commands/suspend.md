# <C-z>: suspend vibi to the parent shell

Suspend vibi and return to the parent shell, as |:suspend| does. Works in
normal and visual mode. In visual mode, the selection stays when you
resume.

vibi pauses input, restores the screen and terminal settings, and sends
`SIGTSTP` to itself. Run `fg` in the shell to resume. On resume, vibi reads
the current terminal size and redraws the full screen.

Without an interactive terminal (`--headless`), `<C-z>` does nothing and
shows an information message.

See also: |:suspend| |:!| |shell|
