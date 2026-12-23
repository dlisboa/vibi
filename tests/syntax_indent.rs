//! `=`, `o` and `<CR>` with the indent queries (`syntax::indent`).
//!
//! Most tests take a snippet with the correct indent, remove the indent,
//! run `=G` and expect the snippet again. A snippet shows one level as four
//! spaces. The buffer uses one tab per level.

use vibi::core::changeset::ChangeSet;
use vibi::core::cursor::Cursors;
use vibi::testing::harness::Harness;

/// A harness with `text` as a `language` buffer that indents with tabs.
fn buffer(text: &str, language: &'static str) -> Harness {
    let mut h = Harness::new("|");
    // Not as markup: `|` in the text would be a cursor.
    let (view, doc) = h.app.editor.current_mut();
    doc.apply(ChangeSet::insert(0, 0, text), &mut view.cursors);
    view.cursors = Cursors::single(0);
    doc.set_language(Some(language));
    h.keys(":set noet ts=4<CR>");
    h
}

/// `snippet` with one tab for each four leading spaces.
fn tabs(snippet: &str) -> String {
    let line = |l: &str| {
        let body = l.trim_start_matches(' ');
        let spaces = l.len() - body.len();
        format!(
            "{}{}{body}\n",
            "\t".repeat(spaces / 4),
            " ".repeat(spaces % 4)
        )
    };
    snippet.lines().map(line).collect()
}

/// `=G` on `snippet` without its indent gives `snippet`.
fn check(language: &'static str, snippet: &str) {
    let want = tabs(snippet);
    let lines: Vec<&str> = want.lines().map(str::trim_start).collect();
    let flat = lines.join("\n") + "\n";
    let mut h = buffer(&flat, language);
    h.keys("=G");
    assert_eq!(h.text(), want, "{language}");
}

#[test]
fn rust() {
    check(
        "rust",
        r"impl Foo {
    fn run(&self, a: u8) -> Result<(), String>
    where
        u8: Copy,
    {
        let x = self
            .items
            .iter()
            .map(|i| {
                i + 1
            })
            .collect();
        let y =
            compute(a);
        if a > 0
            && a < 9
        {
            call(
                a,
                y,
            );
        } else if a == 0 {
            let v = vec![
                1,
            ];
        }
        match x {
            Some(n) => n,
            None => {
                0
            }
        }
        let s = Foo {
            a: 1,
        };
    }
}
",
    );
}

#[test]
fn javascript() {
    let snippet = r"class A {
    run(items) {
        const x = items
            .filter(Boolean)
            .map((i) => {
                return i;
            });
        switch (x) {
            case 1:
                break;
            default:
                call({
                    a: 1,
                });
        }
        if (x)
            stop();
        else
            go([
                1,
            ]);
    }
}
";
    check("javascript", snippet);
    check("typescript", snippet);
    check(
        "typescriptreact",
        "const a = (\n    <div\n        id=\"a\"\n    >\n        <b>x</b>\n    </div>\n);\n",
    );
}

#[test]
fn typescript_types() {
    check(
        "typescript",
        "interface A {\n    b: string;\n}\ntype C = {\n    d: number;\n};\nenum E {\n    F,\n}\n",
    );
}

#[test]
fn go() {
    check(
        "go",
        r#"import (
    "fmt"
)

type A struct {
    B int
}

func run(x int) {
    switch x {
    case 1:
        fmt.Println(
            x,
        )
    default:
        return
    }
    if x > 0 {
        go func() {
            run(x - 1)
        }()
    }
}
"#,
    );
}

#[test]
fn c() {
    check(
        "c",
        r"struct a {
    int b;
};

static int run(int x,
    int y)
{
    int v[] = {
        1,
        {2},
    };
    switch (x) {
        case 1:
            break;
        default:
            return 0;
    }
#ifdef X
    x = (a ||
        b ||
        c);
#endif
    int ok =
        a &&
        b;
    if (x)
        return 1;
    else if (y)
    {
        return 2;
    }
    for (;;)
        x++;
    return x;
}
",
    );
}

#[test]
fn lua() {
    check(
        "lua",
        r"local M = {
    a = 1,
}

M.run = function(x)
    if x then
        for i = 1, x do
            print(i)
        end
    elseif x == nil then
        return
    else
        repeat
            x = x - 1
        until x == 0
    end
    call(x, function()
        return 1
    end)
end
",
    );
}

#[test]
fn ruby() {
    check(
        "ruby",
        r"module A
    class B < C
        def run(x,
            y)
            case x
            when 1
                items.each do |i|
                    puts i
                end
            else
                [
                    1,
                ]
            end
            if y
                stop
            elsif x
                go
            else
                wait
            end
        rescue StandardError => e
            raise e
        ensure
            close
        end
    end
end
",
    );
}

#[test]
fn shell() {
    check(
        "shellscript",
        r#"run() {
    case "$1" in
        a)
            echo a
            ;;
        *)
            for f in *
            do
                echo "$f"
            done
            ;;
    esac
    if [[ -n "$1" ]]; then
        while true; do
            break
        done
    elif [[ -z "$2" ]]
    then
        true
    else
        (
            cd /
        )
    fi
}
"#,
    );
}

#[test]
fn fish() {
    check(
        "fish",
        r#"function run
    if test -n "$argv"
        for a in $argv
            echo $a
        end
    else if true
        echo no
    else
        while false
            begin
                echo x
            end
        end
    end
    switch $argv
        case a
            echo a
    end
end
"#,
    );
}

#[test]
fn html() {
    check(
        "html",
        "<div>\n    <ul\n        class=\"a\"\n    >\n        <li>one</li>\n        <br>\n    </ul>\n</div>\n",
    );
}

#[test]
fn a_bracket_in_a_regex_or_a_string_does_not_move_lines() {
    check(
        "javascript",
        "function a() {\n    const r = /[({]/;\n    return r;\n}\n",
    );
}

#[test]
fn a_multiline_macro_stays() {
    let text = "#define A(x)   \\\n    do {         \\\n        x;       \\\n    } while (0)\n";
    let mut h = buffer(text, "c");
    h.keys("=G");
    assert_eq!(h.text(), text);
}

#[test]
fn the_lines_of_a_multiline_string_stay() {
    let text = "fn a() {\nlet s = \"x\n  {\n y\";\nb();\n}\n";
    let mut h = buffer(text, "rust");
    h.keys("=G");
    assert_eq!(h.text(), "fn a() {\n\tlet s = \"x\n  {\n y\";\n\tb();\n}\n");

    let text = "cat <<EOF\n  {\n x\nEOF\n";
    let mut h = buffer(text, "shellscript");
    h.keys("=G");
    assert_eq!(h.text(), text);
}

#[test]
fn a_block_comment_moves_with_its_first_line() {
    let text = "fn a() {\n/* one\n   two\n * three\n */\nb();\n}\n";
    let mut h = buffer(text, "rust");
    h.keys("=G");
    assert_eq!(
        h.text(),
        "fn a() {\n\t/* one\n\t   two\n\t * three\n\t */\n\tb();\n}\n"
    );
}

/// The first line of a script keeps its offset from the tag. The later lines
/// indent as JavaScript.
#[test]
fn html_script_indents_as_javascript_from_its_first_line() {
    let text = "<div>\n<script>\n  if (a) {\n      b();\n  }\n</script>\n</div>\n";
    let mut h = buffer(text, "html");
    h.keys("=G");
    assert_eq!(
        h.text(),
        "<div>\n\t<script>\n\t  if (a) {\n\t  \tb();\n\t  }\n\t</script>\n</div>\n"
    );
}

#[test]
fn code_with_a_syntax_error_uses_the_bracket_rules() {
    let mut h = buffer("fn a() {\nif x {\nb(\n", "rust");
    h.keys("=G");
    assert_eq!(h.text(), "fn a() {\n\tif x {\n\t\tb(\n");
}

#[test]
fn one_line_reindents_from_the_lines_above() {
    let mut h = buffer("fn a() {\n    x\n        .y();\n}\n", "rust");
    h.keys("jj==");
    // The line above has four spaces, so the chain is one tab deeper.
    assert_eq!(h.text(), "fn a() {\n    x\n    \t.y();\n}\n");
}

#[test]
fn o_and_enter_return_to_the_statement_after_a_chain() {
    let text = "fn a() {\n\tb\n\t\t.c();\n}\n";
    let mut h = buffer(text, "rust");
    h.keys("jjod();<Esc>");
    assert_eq!(h.text(), "fn a() {\n\tb\n\t\t.c();\n\td();\n}\n");

    let mut h = buffer(text, "rust");
    h.keys("jjA<CR>d();<Esc>");
    assert_eq!(h.text(), "fn a() {\n\tb\n\t\t.c();\n\td();\n}\n");

    let mut h = buffer(text, "rust");
    h.keys("jOd();<Esc>");
    assert_eq!(h.text(), "fn a() {\n\td();\n\tb\n\t\t.c();\n}\n");
}

#[test]
fn o_after_a_ruby_block_returns_to_the_block_level() {
    let mut h = buffer("def a\n\tb(1,\n\t\t2)\nend\n", "ruby");
    h.keys("jjoc<Esc>");
    assert_eq!(h.text(), "def a\n\tb(1,\n\t\t2)\n\tc\nend\n");
}

#[test]
fn a_new_line_keeps_the_indent_of_a_fragment_and_closes_a_top_level_chain() {
    let mut h = buffer("    let x = 1;\n", "rust");
    h.keys("oy();<Esc>");
    assert_eq!(h.text(), "    let x = 1;\n    y();\n");

    let mut h = buffer("a\n\t.b();\n", "javascript");
    h.keys("joc();<Esc>");
    assert_eq!(h.text(), "a\n\t.b();\nc();\n");
}
