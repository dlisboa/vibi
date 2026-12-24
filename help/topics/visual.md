# Visual mode

|v|       charwise: from the start char to the cursor
|V|       linewise: whole lines
|<C-v>|   blockwise: a rectangle
|gv|      the last selection again

Motions move the cursor and grow the selection; text objects set it
(`vip`); |v_o| goes to the other end. The cursor can go one place past the
last char, to the line break: `v$d` deletes the line break too, `v$hd`
does not. An operator acts on the selection at once:

|v_d| delete   |v_c| change   |v_y| yank   |v_p| paste over
|v_u| lower    |v_U| upper    |v_~| toggle case   |v_r| replace chars
|v_>| indent   |v_<lt>| dedent   |v_=| reindent   |v_J| join
|v_s| surround   |v_gc| toggle comment   |v_:| ex command on the lines

In blockwise mode, |v_I| and |v_A| insert on each line of the block.

With several selections (|<C-n>|, |<A-n>|), operators act on each one.
