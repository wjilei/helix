use super::helpers::{test_key_sequences, AppBuilder};
use helix_view::current_ref;

#[tokio::test(flavor = "multi_thread")]
async fn folding_commands_skip_hidden_lines_and_reveal_search_matches() -> anyhow::Result<()> {
    let mut app = AppBuilder::new()
        .with_input_text("fn #[m|]#ain() {\n    hidden();\n}\nfn next() {}\n")
        .build()?;

    test_key_sequences(
        &mut app,
        vec![
            (
                Some(":set-language rust<ret>zfc"),
                Some(&|app| {
                    let (view, doc) = current_ref!(app.editor);
                    let [fold] = doc.folded_ranges(view.id) else {
                        panic!("expected one closed fold");
                    };
                    assert_eq!(doc.text().char(fold.range.end), '}');
                    let area = view.inner_area(doc);
                    assert_eq!(
                        view.pos_at_screen_coords(doc, area.y + 1, area.x, true),
                        Some(doc.text().line_to_char(3)),
                    );
                }),
            ),
            (
                Some("j"),
                Some(&|app| {
                    let (view, doc) = current_ref!(app.editor);
                    assert_eq!(doc.cursor_line(view.id), 3);
                }),
            ),
            (
                Some("k/hidden<ret>"),
                Some(&|app| {
                    let (view, doc) = current_ref!(app.editor);
                    assert!(doc.folded_ranges(view.id).is_empty());
                    assert_eq!(doc.cursor_line(view.id), 1);
                    assert_eq!(
                        doc.text().to_string(),
                        "fn main() {\n    hidden();\n}\nfn next() {}\n"
                    );
                }),
            ),
        ],
        false,
    )
    .await
}
