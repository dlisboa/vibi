# :suspend: suspend vibi to the parent shell

Suspend vibi and return to the parent shell. vibi pauses input, restores
the screen and terminal settings, and sends `SIGTSTP` to itself.

Run `fg` in the shell to resume vibi. On resume, vibi enters raw mode and
the alternate screen again, reads the current terminal size, and redraws
the full screen.

Without an interactive terminal (`--headless`), `:suspend` does nothing and
shows an information message.

See also: |<C-z>| |:!| |shell|
