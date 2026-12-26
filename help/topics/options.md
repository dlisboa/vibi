# Options

Change an option with |:set| until vibi ends, or in `user_config.rs` for
good (|config|).

|'tabstop'|         `ts`   the width of a tab stop
|'expandtab'|       `et`   insert spaces for tabs
|'scrolloff'|       `so`   lines to keep around the cursor
|'number'|          `nu`   line numbers
|'relativenumber'|  `rnu`  relative line numbers
|'cursorline'|      `cul`  highlight the cursor line
|'wrap'|            `wrap` wrap long lines
|'textwidth'|       `tw`   maximum width for hard-wrap and :reflow
|'autowrap'|        `aw`   hard-wrap while typing past textwidth
|'list'|            `list` show whitespace
|'indentguides'|    `ig`   vertical indent guides
|'matchbrackets'|   `mb`   highlight matching brackets
|'colorcolumn'|     `cc`   a vertical guide column
|'autopairs'|       `ap`   insert closing brackets and quotes
|'autoformat'|      `af`   format the buffer before saving
|'mouse'|           `mouse` click, drag and wheel
|'filetype'|        `ft`   the language of the buffer (buffer-local)
|'editorconfig'|    `ec`   load and apply .editorconfig files
|'inlayhints'|      `ih`   show LSP inlay hints inline

`:set` alone lists the on/off options and whether each is on or off.
