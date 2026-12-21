# 'autowrap': hard-wrap while typing past textwidth

`'autowrap'` `'aw'`, on/off, default on

When |'textwidth'| is non-zero, break the current line at a word boundary
as you type past that column in insert mode.

In code buffers, only comments and blockquotes wrap automatically, and each
new line continues the comment prefix. In plain text and Markdown buffers,
prose, blockquotes, and lists wrap automatically. The wrap joins the insert
undo session.

Change it with `:set noaw` (|:set|) or in `user_config.rs` (|config|).

See also: |options| |'textwidth'| |:reflow|
