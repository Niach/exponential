use super::Editor;
use crate::components::{
    Block, BlockEvent, BlockKind, BlockRecord, CalloutVariant, Delete, DeleteBack,
    ExitCodeBlock, IndentBlock, InlineTextTree, Newline, OutdentBlock, Paste,
};
use gpui::{App, AppContext, ClipboardItem, Entity, EntityInputHandler, TestAppContext};

#[gpui::test]
async fn request_quote_break_creates_new_root_leaf_quote_group(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> first".to_string(), None));

    editor.update(cx, |editor, cx| {
        let quote = editor.document.first_root().expect("root quote").clone();
        editor.on_block_event(quote, &BlockEvent::RequestQuoteBreak, cx);

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "first");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.read(cx).quote_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "> first\n\n> ");
        assert_eq!(editor.pending_focus, Some(visible[1].entity.entity_id()));
    });
}

// EXP-277 vendoring: typing past standalone images.
#[gpui::test]
async fn request_newline_on_a_standalone_image_inserts_an_empty_paragraph_below(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));
    editor.update(cx, |editor, cx| {
        let image = editor.document.first_root().expect("image block").clone();
        assert!(image.read(cx).renders_as_standalone_image());
        editor.on_block_event(
            image.clone(),
            &BlockEvent::RequestNewline {
                trailing: InlineTextTree::plain(String::new()),
                source_already_mutated: false,
            },
            cx,
        );
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 2);
        let landing = visible[1].entity.clone();
        assert_eq!(landing.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(landing.read(cx).display_text(), "");
        assert_eq!(editor.pending_focus, Some(landing.entity_id()));
        // The image block's source is untouched.
        assert_eq!(visible[0].entity.read(cx).display_text(), "![a](p.png)");
    });
}

// EXP-285: typing while a rendered image is focused routes below it.
#[gpui::test]
async fn typing_on_a_standalone_image_inserts_the_text_in_a_paragraph_below(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));
    editor.update(cx, |editor, cx| {
        let image = editor.document.first_root().expect("image block").clone();
        assert!(image.read(cx).renders_as_standalone_image());
        editor.on_block_event(
            image.clone(),
            &BlockEvent::RequestTypeBelowStructural {
                text: "hi".to_string(),
            },
            cx,
        );
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 2);
        let landing = visible[1].entity.clone();
        assert_eq!(landing.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(landing.read(cx).display_text(), "hi");
        assert_eq!(landing.read(cx).selected_range, 2..2);
        assert_eq!(editor.pending_focus, Some(landing.entity_id()));
        // The image block's source is untouched.
        assert_eq!(visible[0].entity.read(cx).display_text(), "![a](p.png)");
    });
}

// EXP-1221: Tab on a rendered image moved its four spaces into the
// paragraph below, so the next typed text saved as indented code.
#[gpui::test]
async fn tab_on_a_standalone_image_moves_below_without_inserting_spaces(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let image = editor.document.first_root().expect("image block").clone();
            assert!(image.read(cx).showing_rendered_image());
            image.update(cx, |block, block_cx| {
                block.on_indent_block(&IndentBlock, window, block_cx);
            });
        });
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let visible = editor.document.visible_blocks().to_vec();
            assert_eq!(visible.len(), 2);
            assert_eq!(visible[0].entity.read(cx).display_text(), "![a](p.png)");
            let landing = visible[1].entity.clone();
            assert_eq!(landing.read(cx).kind(), BlockKind::Paragraph);
            assert_eq!(landing.read(cx).display_text(), "");
            assert_eq!(editor.pending_focus, Some(landing.entity_id()));
            landing.update(cx, |block, block_cx| {
                block.replace_text_in_range(None, "x", window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let markdown = editor.markdown(cx);
        assert_eq!(markdown, "![a](p.png)\n\nx");
        assert!(!markdown.lines().any(|line| line.starts_with("    ")));
    });
}

#[gpui::test]
async fn shift_tab_on_a_standalone_image_is_a_no_op(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let image = editor.document.first_root().expect("image block").clone();
            image.update(cx, |block, block_cx| {
                block.on_outdent_block(&OutdentBlock, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        assert_eq!(editor.document.visible_blocks().len(), 1);
        assert_eq!(editor.markdown(cx), "![a](p.png)");
    });
}

// EXP-1221: Tab at the start of a root paragraph still indents what the
// user sees, but the saved markdown stays a paragraph after a reload.
#[gpui::test]
async fn tab_at_paragraph_start_never_saves_an_indented_code_block(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "hello".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let paragraph = editor.document.first_root().expect("paragraph").clone();
            paragraph.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_indent_block(&IndentBlock, window, block_cx);
            });
            assert_eq!(paragraph.read(cx).display_text(), "    hello");
        });
    });

    let markdown = editor.update(cx, |editor, cx| editor.markdown(cx));
    assert_eq!(markdown, "hello");
    let reloaded = cx.new(|cx| Editor::from_markdown(cx, markdown, None));
    reloaded.update(cx, |editor, cx| {
        let root = editor.document.first_root().expect("paragraph").clone();
        assert_eq!(root.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(root.read(cx).display_text(), "hello");
    });
}

#[gpui::test]
async fn typing_on_a_standalone_image_reuses_an_empty_neighbor_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));
    editor.update(cx, |editor, cx| {
        let image = editor.document.first_root().expect("image block").clone();
        // Enter-on-image first: creates the empty paragraph below.
        editor.on_block_event(
            image.clone(),
            &BlockEvent::RequestNewline {
                trailing: InlineTextTree::plain(String::new()),
                source_already_mutated: false,
            },
            cx,
        );
        assert_eq!(editor.document.visible_blocks().len(), 2);
        // Typing on the image must reuse that paragraph, not stack a
        // second empty.
        editor.on_block_event(
            image.clone(),
            &BlockEvent::RequestTypeBelowStructural {
                text: "x".to_string(),
            },
            cx,
        );
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[1].entity.read(cx).display_text(), "x");
        assert_eq!(editor.pending_focus, Some(visible[1].entity.entity_id()));
    });
}

// EXP-285: a multiline paste on a rendered image routes below it too —
// the old title split spliced the lines into the `![alt](src)` source.
#[gpui::test]
async fn multiline_paste_on_a_standalone_image_lands_below_and_keeps_the_source(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));

    cx.update(|window, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("one\ntwo".to_string()));
        editor.update(cx, |editor, cx| {
            let image = editor.document.first_root().expect("image block").clone();
            assert!(image.read(cx).showing_rendered_image());
            image.update(cx, |block, block_cx| {
                block.on_paste(&Paste, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 3);
        // The image block's source is untouched.
        assert_eq!(visible[0].entity.read(cx).display_text(), "![a](p.png)");
        assert_eq!(visible[1].entity.read(cx).display_text(), "one");
        assert_eq!(visible[2].entity.read(cx).display_text(), "two");
        assert_eq!(
            editor.document.markdown_text(cx),
            "![a](p.png)\n\none\n\ntwo"
        );
    });
}

#[gpui::test]
async fn backspace_on_a_standalone_image_deletes_the_image_block(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "before\n\n![a](p.png)".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let image = editor.document.visible_blocks()[1].entity.clone();
            assert!(image.read(cx).renders_as_standalone_image());
            image.update(cx, |block, block_cx| {
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).display_text(), "before");
        // The old fall-through merged the raw source into the paragraph.
        assert_eq!(editor.document.markdown_text(cx), "before");
    });
}

// EXP-451: Delete at the end of a block joins the next block, like
// Backspace at offset 0 joins the previous one.
#[gpui::test]
async fn delete_at_end_of_paragraph_merges_the_next_paragraph(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "alpha\n\nbeta".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        let merged = visible[0].entity.clone();
        assert_eq!(merged.read(cx).display_text(), "alphabeta");
        assert_eq!(merged.read(cx).selected_range, 5..5);
        assert_eq!(editor.pending_focus, Some(merged.entity_id()));
        assert_eq!(editor.document.markdown_text(cx), "alphabeta");
    });

    // Reversible: undo restores the two original paragraphs.
    editor.update(cx, |editor, cx| {
        editor.undo_document(cx);
        assert_eq!(editor.document.markdown_text(cx), "alpha\n\nbeta");
    });
}

#[gpui::test]
async fn delete_at_end_of_paragraph_pulls_the_next_heading_text_in(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "alpha\n\n# Head".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[0].entity.read(cx).display_text(), "alphaHead");
        assert_eq!(editor.document.markdown_text(cx), "alphaHead");
    });
}

#[gpui::test]
async fn delete_at_end_of_paragraph_pulls_the_next_list_item_in(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "text\n\n- item".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[0].entity.read(cx).display_text(), "textitem");
        assert_eq!(editor.document.markdown_text(cx), "textitem");
    });
}

// An empty paragraph forward-deletes by removing itself so the following
// block keeps its kind.
#[gpui::test]
async fn delete_on_an_empty_paragraph_keeps_the_next_heading(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "alpha\n\n# Head".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                let end = block.visible_len();
                block.replace_text_in_visible_range(0..end, "", None, false, block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        let heading = visible[0].entity.clone();
        assert_eq!(heading.read(cx).kind(), BlockKind::Heading { level: 1 });
        assert_eq!(heading.read(cx).display_text(), "Head");
        assert_eq!(heading.read(cx).selected_range, 0..0);
        assert_eq!(editor.pending_focus, Some(heading.entity_id()));
        assert_eq!(editor.document.markdown_text(cx), "# Head");
    });
}

#[gpui::test]
async fn delete_at_end_of_paragraph_removes_a_following_separator(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "alpha\n\n---\n\nbeta".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].entity.read(cx).display_text(), "alpha");
        assert_eq!(visible[1].entity.read(cx).display_text(), "beta");
        assert_eq!(editor.document.markdown_text(cx), "alpha\n\nbeta");
    });
}

// Backspace at the start of the paragraph below a rule removes the rule
// and keeps the paragraph: the old merge appended "beta" to the
// Separator's title, which serializes as a bare `---`, so the text was
// lost on save ("alpha\n\n---").
#[gpui::test]
async fn backspace_at_start_of_paragraph_below_a_separator_removes_the_rule(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "alpha\n\n---\n\nbeta".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let visible = editor.document.visible_blocks();
            assert_eq!(visible.len(), 3);
            assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Separator);
            let below = visible[2].entity.clone();
            below.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        // Exactly one block goes, the caret block keeps its text.
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].entity.read(cx).display_text(), "alpha");
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
        let below = visible[1].entity.clone();
        assert_eq!(below.read(cx).display_text(), "beta");
        assert_eq!(below.read(cx).kind(), BlockKind::Paragraph);
        // The caret stays in the paragraph below, at offset 0.
        assert_eq!(editor.pending_focus, Some(below.entity_id()));
        assert_eq!(below.read(cx).cursor_offset(), 0);
        // A deleted break takes exactly one newline (EXP-1018).
        assert_eq!(editor.document.markdown_text(cx), "alpha\n\nbeta");
    });
}

// The rule's children re-parent in its place, like the forward path.
// A separator's children are always visible right after it, so the
// keyboard never reaches this arm with one; the handler is driven
// directly on the cached visible snapshot to lock the re-parenting.
#[gpui::test]
async fn backspace_below_a_separator_reparents_its_children(cx: &mut TestAppContext) {
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "alpha\n\n---\n\nbeta".to_string(), None));

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks().to_vec();
        let separator = visible[1].entity.clone();
        let below = visible[2].entity.clone();
        let child = Editor::new_block(cx, BlockRecord::paragraph("child"));
        // Attached without a structure rebuild so the snapshot still
        // lists the separator directly before `beta`.
        separator.update(cx, |block, _cx| block.children.push(child.clone()));

        let content = below.read(cx).record.title.clone();
        editor.on_block_event(
            below.clone(),
            &BlockEvent::RequestMergeIntoPrev { content },
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0].entity.read(cx).display_text(), "alpha");
        assert_eq!(visible[1].entity.entity_id(), child.entity_id());
        assert_eq!(visible[1].entity.read(cx).display_text(), "child");
        assert_eq!(visible[2].entity.entity_id(), below.entity_id());
        assert_eq!(visible[2].entity.read(cx).display_text(), "beta");
        assert!(
            editor
                .document
                .visible_blocks()
                .iter()
                .all(|block| block.entity.read(cx).kind() != BlockKind::Separator)
        );
        assert_eq!(editor.pending_focus, Some(below.entity_id()));
        assert_eq!(editor.document.markdown_text(cx), "alpha\n\nchild\n\nbeta");
    });
}

// Backspace at the start of the paragraph below a table leaves both
// untouched: a table serializes its cells and drops the block title, so
// the old merge lost the paragraph on save.
#[gpui::test]
async fn backspace_at_start_of_paragraph_below_a_table_is_a_no_op(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let markdown = "| A | B |\n| --- | --- |\n| 1 | 2 |\n\nbeta".to_string();
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown.clone(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let visible = editor.document.visible_blocks();
            assert_eq!(visible.len(), 2);
            assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Table);
            let below = visible[1].entity.clone();
            below.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[1].entity.read(cx).display_text(), "beta");
        assert_eq!(editor.document.markdown_text(cx), markdown);
    });
}

// Web parity with the forward path (EXP-285): Backspace at the start of
// the paragraph below a rendered image selects the image; the old merge
// spliced "beta" onto the `![a](p.png)` source.
#[gpui::test]
async fn backspace_at_start_of_paragraph_below_an_image_focuses_the_image(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)\n\nbeta".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let below = editor.document.visible_blocks()[1].entity.clone();
            below.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        let image = visible[0].entity.clone();
        assert!(image.read(cx).renders_as_standalone_image());
        assert_eq!(editor.pending_focus, Some(image.entity_id()));
        assert_eq!(visible[1].entity.read(cx).display_text(), "beta");
        assert_eq!(editor.document.markdown_text(cx), "![a](p.png)\n\nbeta");
    });
}

// Web parity: Delete before a rendered image selects the image block; the
// next Delete on the focused image removes it (EXP-285).
#[gpui::test]
async fn delete_at_end_of_paragraph_before_an_image_focuses_the_image(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "before\n\n![a](p.png)".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        let image = visible[1].entity.clone();
        assert!(image.read(cx).renders_as_standalone_image());
        assert_eq!(editor.pending_focus, Some(image.entity_id()));
        // The image block's source is untouched.
        assert_eq!(editor.document.markdown_text(cx), "before\n\n![a](p.png)");
    });
}

#[gpui::test]
async fn delete_at_end_of_paragraph_before_a_code_block_is_a_no_op(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "alpha\n\n```\ncode\n```".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        assert_eq!(editor.document.visible_blocks().len(), 2);
        assert_eq!(editor.document.markdown_text(cx), "alpha\n\n```\ncode\n```");
    });
}

#[gpui::test]
async fn delete_at_the_end_of_the_last_block_is_a_no_op(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "alpha".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let first = editor.document.visible_blocks()[0].entity.clone();
            first.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        assert_eq!(editor.document.visible_blocks().len(), 1);
        assert_eq!(editor.document.markdown_text(cx), "alpha");
    });
}

// EXP-285: the textarea "click below the text" affordance.
#[gpui::test]
async fn focus_document_end_places_the_caret_at_the_end_of_the_last_block(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "alpha\n\nbeta".to_string(), None));
    editor.update(cx, |editor, cx| {
        let before = editor.document.markdown_text(cx);
        editor.focus_document_end(cx);
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 2);
        let last = visible[1].entity.clone();
        assert_eq!(editor.pending_focus, Some(last.entity_id()));
        assert_eq!(last.read(cx).selected_range, 4..4);
        // No structural change, nothing to phantom-save.
        assert_eq!(editor.document.markdown_text(cx), before);
    });
}

#[gpui::test]
async fn focus_document_end_after_a_trailing_image_ensures_a_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));
    editor.update(cx, |editor, cx| {
        editor.focus_document_end(cx);
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 2);
        let landing = visible[1].entity.clone();
        assert_eq!(landing.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(landing.read(cx).display_text(), "");
        assert_eq!(editor.pending_focus, Some(landing.entity_id()));
    });
}

#[gpui::test]
async fn arrow_down_past_a_trailing_standalone_image_lands_on_a_new_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));
    editor.update(cx, |editor, cx| {
        let image = editor.document.first_root().expect("image block").clone();
        editor.on_block_event(
            image.clone(),
            &BlockEvent::RequestFocusNext { preferred_x: None },
            cx,
        );
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 2);
        let landing = visible[1].entity.clone();
        assert_eq!(landing.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(editor.pending_focus, Some(landing.entity_id()));
    });
}

#[gpui::test]
async fn arrow_up_above_a_leading_standalone_image_inserts_a_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "![a](p.png)".to_string(), None));
    editor.update(cx, |editor, cx| {
        let image = editor.document.first_root().expect("image block").clone();
        editor.on_block_event(
            image.clone(),
            &BlockEvent::RequestFocusPrev { preferred_x: None },
            cx,
        );
        let visible = editor.document.visible_blocks().to_vec();
        assert_eq!(visible.len(), 2);
        let landing = visible[0].entity.clone();
        assert_eq!(landing.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(editor.pending_focus, Some(landing.entity_id()));
        assert_eq!(visible[1].entity.entity_id(), image.entity_id());
    });
}

#[gpui::test]
async fn typing_quote_shortcut_immediately_refreshes_rendered_quote_metadata(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor
            .document
            .first_root()
            .expect("root paragraph")
            .clone();
        paragraph.update(cx, |block, cx| {
            block.prepare_undo_capture(crate::components::UndoCaptureKind::CoalescibleText, cx);
            block.replace_text_in_visible_range(0..0, "> ", None, false, cx);
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "");
        assert_eq!(visible[0].entity.read(cx).quote_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "> ");
    });
}

#[gpui::test]
async fn footnote_reference_jump_and_backref_follow_in_place_definition(
    cx: &mut TestAppContext,
) {
    let markdown = "alpha[^note]\n\n[^note]: Footnote body".to_string();
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor
            .document
            .first_root()
            .expect("reference paragraph")
            .clone();
        let definition = editor
            .document
            .visible_blocks()
            .iter()
            .find(|visible| visible.entity.read(cx).kind() == BlockKind::FootnoteDefinition)
            .expect("footnote definition block")
            .entity
            .clone();

        editor.on_block_event(
            paragraph.clone(),
            &BlockEvent::RequestJumpToFootnoteDefinition {
                id: "note".to_string(),
            },
            cx,
        );
        assert_eq!(editor.pending_focus, Some(definition.entity_id()));
        assert_eq!(definition.read(cx).selected_range, 0..0);

        let expected_backref_range = paragraph
            .read(cx)
            .current_range_for_footnote_occurrence(0)
            .expect("resolved footnote occurrence");
        editor.on_block_event(
            definition.clone(),
            &BlockEvent::RequestJumpToFootnoteBackref {
                id: "note".to_string(),
            },
            cx,
        );
        assert_eq!(editor.pending_focus, Some(paragraph.entity_id()));
        assert_eq!(paragraph.read(cx).selected_range, expected_backref_range);
    });
}

#[gpui::test]
async fn image_block_insert_preserves_surrounding_paragraph_text(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "beforeafter".to_string(), None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor.document.first_root().expect("paragraph").clone();
        editor.insert_image_block_after_paragraph(
            &paragraph,
            &InlineTextTree::plain("before"),
            "![image](./assets/image.png)",
            &InlineTextTree::plain("after"),
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0].entity.read(cx).display_text(), "before");
        assert_eq!(
            visible[1].entity.read(cx).display_text(),
            "![image](./assets/image.png)"
        );
        assert!(visible[1].entity.read(cx).image_runtime().is_some());
        assert_eq!(visible[2].entity.read(cx).display_text(), "after");
    });
}

#[gpui::test]
async fn image_paste_text_in_code_block_stays_inside_block(cx: &mut TestAppContext) {
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "```\nbeforeafter\n```".to_string(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.first_root().expect("code block").clone();
        editor.replace_current_block_selection_with_image_text(
            &block,
            &InlineTextTree::plain("before"),
            "![image](./assets/image.png)",
            &InlineTextTree::plain("after"),
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::CodeBlock { language: None }
        );
        assert_eq!(
            visible[0].entity.read(cx).display_text(),
            "before![image](./assets/image.png)after"
        );
    });
}

#[gpui::test]
async fn typing_callout_shortcut_materializes_body_and_focuses_it(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor
            .document
            .first_root()
            .expect("root paragraph")
            .clone();
        paragraph.update(cx, |block, cx| {
            block.prepare_undo_capture(crate::components::UndoCaptureKind::CoalescibleText, cx);
            block.replace_text_in_visible_range(0..0, "> [!NOTE]", None, false, cx);
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::Callout(CalloutVariant::Note)
        );
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.read(cx).quote_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "> [!NOTE]\n> ");
        assert_eq!(editor.pending_focus, Some(visible[1].entity.entity_id()));
    });
}

#[gpui::test]
async fn typing_numbered_list_shortcut_after_separator_preserves_group_boundary(
    cx: &mut TestAppContext,
) {
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "1. aa\n2. bb\n3. cc".to_string(), None));

    let separator_id = editor.update(cx, |editor, cx| {
        let separator = Editor::new_block(cx, BlockRecord::paragraph(String::new()));
        editor.document.insert_blocks_at(
            None,
            editor.document.root_count(),
            vec![separator.clone()],
            cx,
        );
        separator.entity_id()
    });

    editor.update(cx, |editor, cx| {
        let separator = editor
            .document
            .block_entity_by_id(separator_id)
            .expect("separator paragraph");
        assert!(separator.read(cx).list_group_separator_candidate);
        separator.update(cx, |block, cx| {
            block.prepare_undo_capture(crate::components::UndoCaptureKind::CoalescibleText, cx);
            block.replace_text_in_visible_range(0..0, "1. ", None, false, cx);
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 5);
        assert_eq!(visible[0].entity.read(cx).list_ordinal, Some(1));
        assert_eq!(visible[1].entity.read(cx).list_ordinal, Some(2));
        assert_eq!(visible[2].entity.read(cx).list_ordinal, Some(3));
        assert_eq!(visible[3].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[3].entity.read(cx).display_text(), "");
        assert_eq!(visible[4].entity.entity_id(), separator_id);
        assert_eq!(
            visible[4].entity.read(cx).kind(),
            BlockKind::NumberedListItem
        );
        assert_eq!(visible[4].entity.read(cx).display_text(), "");
        assert_eq!(visible[4].entity.read(cx).list_ordinal, Some(1));
        assert_eq!(
            editor.document.markdown_text(cx),
            "1. aa\n2. bb\n3. cc\n\n1. "
        );
    });
}

#[gpui::test]
async fn request_indent_nests_non_empty_list_item(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "- a\n- b".to_string(), None));

    editor.update(cx, |editor, cx| {
        let second = editor.document.visible_blocks()[1].entity.clone();
        editor.on_block_event(second, &BlockEvent::RequestIndent, cx);

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(
            visible[1].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[1].entity.read(cx).render_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "- a\n  - b");
    });
}

#[gpui::test]
async fn request_outdent_lifts_list_child_paragraph_after_parent(cx: &mut TestAppContext) {
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "- item\n\n  child text".to_string(), None));

    let child_id = editor.update(cx, |editor, cx| {
        let child = editor.document.visible_blocks()[1].entity.clone();
        editor.on_block_event(child.clone(), &BlockEvent::RequestOutdent, cx);
        child.entity_id()
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[0].entity.read(cx).display_text(), "item");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "child text");
        assert_eq!(visible[1].entity.read(cx).render_depth, 0);
        assert_eq!(visible[1].entity.entity_id(), child_id);
        assert_eq!(editor.document.markdown_text(cx), "- item\n\nchild text");
    });
}

#[gpui::test]
async fn empty_list_child_paragraph_backspace_outdents_to_root(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "- item\n\n  child".to_string(), None));

    let child_id = editor.update(cx, |editor, _cx| {
        editor.document.visible_blocks()[1].entity.entity_id()
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let child = editor.document.visible_blocks()[1].entity.clone();
            child.update(cx, |block, block_cx| {
                block.prepare_undo_capture(
                    crate::components::UndoCaptureKind::NonCoalescible,
                    block_cx,
                );
                block.replace_text_in_visible_range(
                    0..block.visible_len(),
                    "",
                    None,
                    false,
                    block_cx,
                );
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.entity_id(), child_id);
        assert_eq!(visible[1].entity.read(cx).render_depth, 0);
        assert_eq!(editor.document.markdown_text(cx), "- item\n\n");
    });
}

#[gpui::test]
async fn empty_list_child_paragraph_enter_continues_same_level(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "- item\n\n  child".to_string(), None));

    let child_id = editor.update(cx, |editor, _cx| {
        editor.document.visible_blocks()[1].entity.entity_id()
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let child = editor.document.visible_blocks()[1].entity.clone();
            child.update(cx, |block, block_cx| {
                block.prepare_undo_capture(
                    crate::components::UndoCaptureKind::NonCoalescible,
                    block_cx,
                );
                block.replace_text_in_visible_range(
                    0..block.visible_len(),
                    "",
                    None,
                    false,
                    block_cx,
                );
                block.move_to(0, block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.entity_id(), child_id);
        assert_eq!(visible[1].entity.read(cx).render_depth, 1);
        assert_eq!(visible[2].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[2].entity.read(cx).display_text(), "");
        assert_eq!(visible[2].entity.read(cx).render_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "- item\n  \n  ");
    });
}

#[gpui::test]
async fn trailing_fence_line_enter_closes_code_block(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "```rust\nlet x = 1;\n```".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let block = editor.document.visible_blocks()[0].entity.clone();
            block.update(cx, |block, block_cx| {
                // Type a closing fence on a fresh last line, then Enter.
                let end = block.visible_len();
                block.replace_text_in_visible_range(end..end, "\n```", None, false, block_cx);
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::CodeBlock {
                language: Some("rust".into())
            }
        );
        assert_eq!(visible[0].entity.read(cx).display_text(), "let x = 1;");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(
            editor.document.markdown_text(cx),
            "```rust\nlet x = 1;\n```\n\n"
        );
    });
}

#[gpui::test]
async fn setext_equals_underline_enter_promotes_previous_paragraph_to_h1(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "Title\n\n=====".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let underline = editor.document.visible_blocks()[1].entity.clone();
            underline.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::Heading { level: 1 }
        );
        assert_eq!(visible[0].entity.read(cx).display_text(), "Title");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(editor.document.markdown_text(cx), "# Title\n\n");
    });

    // Reversible: undo restores the two original paragraphs.
    editor.update(cx, |editor, cx| {
        editor.undo_document(cx);
        assert_eq!(editor.document.markdown_text(cx), "Title\n\n=====");
    });
}

#[gpui::test]
async fn setext_dash_underline_enter_promotes_previous_paragraph_to_h2(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    // A bare "-----" in source parses as a thematic break, so simulate the
    // user typing the underline into the paragraph below the title instead.
    let editor = cx.new(|cx| Editor::from_markdown(cx, "Title\n\nx".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let underline = editor.document.visible_blocks()[1].entity.clone();
            underline.update(cx, |block, block_cx| {
                let end = block.visible_len();
                block.replace_text_in_visible_range(0..end, "-----", None, false, block_cx);
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::Heading { level: 2 }
        );
        assert_eq!(visible[0].entity.read(cx).display_text(), "Title");
        assert_eq!(editor.document.markdown_text(cx), "## Title\n\n");
    });
}

#[gpui::test]
async fn typing_three_dashes_becomes_a_separator_without_enter(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "Title\n\nx".to_string(), None));

    cx.update(|_window, cx| {
        editor.update(cx, |editor, cx| {
            let block = editor.document.visible_blocks()[1].entity.clone();
            block.update(cx, |block, block_cx| {
                let end = block.visible_len();
                block.replace_text_in_visible_range(0..end, "", None, false, block_cx);
                for offset in 0..3 {
                    block.replace_text_in_visible_range(
                        offset..offset,
                        "-",
                        None,
                        false,
                        block_cx,
                    );
                }
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Separator);
        assert_eq!(visible[2].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[2].entity.read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn pasting_three_dashes_stays_a_paragraph_until_enter(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    cx.update(|_window, cx| {
        editor.update(cx, |editor, cx| {
            let block = editor.document.visible_blocks()[0].entity.clone();
            block.update(cx, |block, block_cx| {
                block.replace_text_in_visible_range(0..0, "---", None, false, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
    });
}

#[gpui::test]
async fn dash_underline_without_heading_target_stays_a_separator(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let block = editor.document.visible_blocks()[0].entity.clone();
            block.update(cx, |block, block_cx| {
                block.replace_text_in_visible_range(0..0, "-----", None, false, block_cx);
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Separator);
    });
}

#[gpui::test]
async fn equals_underline_without_heading_target_stays_a_paragraph(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let block = editor.document.visible_blocks()[0].entity.clone();
            block.update(cx, |block, block_cx| {
                block.replace_text_in_visible_range(0..0, "=====", None, false, block_cx);
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[0].entity.read(cx).display_text(), "=====");
    });
}

#[gpui::test]
async fn delimiter_row_enter_forms_native_table(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| {
        Editor::from_markdown(cx, "| Name | Score |\n\n| --- | --- |".to_string(), None)
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let delimiter = editor.document.root_blocks()[1].clone();
            delimiter.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let roots = editor.document.root_blocks();
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].read(cx).kind(), BlockKind::Table);
        let table = roots[0].read(cx).record.table.clone().expect("table");
        assert_eq!(table.header.len(), 2);
        assert_eq!(table.header[0].serialize_markdown(), "Name");
        assert!(table.rows.is_empty());
        assert_eq!(roots[1].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(
            editor.document.markdown_text(cx),
            "| Name | Score |\n| --- | --- |\n\n"
        );
    });

    // Reversible in one step back to the two source paragraphs.
    editor.update(cx, |editor, cx| {
        editor.undo_document(cx);
        assert_eq!(
            editor.document.markdown_text(cx),
            "| Name | Score |\n\n| --- | --- |"
        );
    });
}

#[gpui::test]
async fn pipe_row_below_table_is_absorbed_as_a_row(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| {
        Editor::from_markdown(cx, "| Name | Score |\n\n| --- | --- |".to_string(), None)
    });

    // Form the table.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let delimiter = editor.document.root_blocks()[1].clone();
            delimiter.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    // Type a body row into the paragraph below the table and press Enter.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let row = editor.document.root_blocks()[1].clone();
            row.update(cx, |block, block_cx| {
                block.replace_text_in_visible_range(
                    0..0,
                    "| Alice | 10 |",
                    None,
                    false,
                    block_cx,
                );
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let roots = editor.document.root_blocks();
        assert_eq!(roots[0].read(cx).kind(), BlockKind::Table);
        let table = roots[0].read(cx).record.table.clone().expect("table");
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0][0].serialize_markdown(), "Alice");
        assert_eq!(table.rows[0][1].serialize_markdown(), "10");
        assert_eq!(roots[1].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(roots[1].read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn pipeless_delimiter_row_enter_forms_native_table(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "Name | Score\n\n---- | ----".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let delimiter = editor.document.root_blocks()[1].clone();
            delimiter.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let roots = editor.document.root_blocks();
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[0].read(cx).kind(), BlockKind::Table);
        let table = roots[0].read(cx).record.table.clone().expect("table");
        assert_eq!(table.header.len(), 2);
        assert_eq!(table.header[0].serialize_markdown(), "Name");
        assert_eq!(table.header[1].serialize_markdown(), "Score");
        assert!(table.rows.is_empty());
        assert_eq!(roots[1].read(cx).kind(), BlockKind::Paragraph);
    });
}

#[gpui::test]
async fn pipeless_row_below_table_is_absorbed_as_a_row(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "Name | Score\n\n---- | ----".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let delimiter = editor.document.root_blocks()[1].clone();
            delimiter.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    // A pipeless body row with the table's column count is absorbed.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let row = editor.document.root_blocks()[1].clone();
            row.update(cx, |block, block_cx| {
                block.replace_text_in_visible_range(0..0, "Alice | 10", None, false, block_cx);
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let roots = editor.document.root_blocks();
        assert_eq!(roots[0].read(cx).kind(), BlockKind::Table);
        let table = roots[0].read(cx).record.table.clone().expect("table");
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0][0].serialize_markdown(), "Alice");
        assert_eq!(table.rows[0][1].serialize_markdown(), "10");
        assert_eq!(roots[1].read(cx).kind(), BlockKind::Paragraph);
    });
}

#[gpui::test]
async fn ragged_pipeless_row_below_table_is_padded_to_width(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx
        .new(|cx| Editor::from_markdown(cx, "A | B | C\n\n--- | --- | ---".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let delimiter = editor.document.root_blocks()[1].clone();
            delimiter.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    // Two cells typed under a three-column table: absorbed as a row and
    // padded to the header width, matching how pasted ragged rows behave.
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let row = editor.document.root_blocks()[1].clone();
            row.update(cx, |block, block_cx| {
                block.replace_text_in_visible_range(0..0, "one | two", None, false, block_cx);
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let table = editor.document.root_blocks()[0]
            .read(cx)
            .record
            .table
            .clone()
            .expect("table");
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0].len(), 3);
        assert_eq!(table.rows[0][0].serialize_markdown(), "one");
        assert_eq!(table.rows[0][1].serialize_markdown(), "two");
        assert_eq!(table.rows[0][2].serialize_markdown(), "");
    });
}

#[gpui::test]
async fn lone_pipe_row_without_table_context_stays_a_paragraph(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let block = editor.document.root_blocks()[0].clone();
            block.update(cx, |block, block_cx| {
                block.replace_text_in_visible_range(0..0, "| a | b |", None, false, block_cx);
                block.move_to(block.visible_len(), block_cx);
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let roots = editor.document.root_blocks();
        assert_eq!(roots[0].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(roots[0].read(cx).display_text(), "| a | b |");
    });
}

#[gpui::test]
async fn raw_like_block_exit_shortcut_creates_plain_text_block(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let cases = [
        (
            BlockRecord::html("<div>\ncontent\n</div>"),
            BlockKind::HtmlBlock,
            "<div>\ncontent\n</div>",
        ),
        (
            BlockRecord::mermaid("```mermaid\nflowchart LR\nA-->B\n```"),
            BlockKind::MermaidBlock,
            "```mermaid\nflowchart LR\nA-->B\n```",
        ),
        (
            BlockRecord::raw_markdown("::: custom\ncontent\n:::"),
            BlockKind::RawMarkdown,
            "::: custom\ncontent\n:::",
        ),
        (
            BlockRecord::comment("<!--\ncomment\n-->"),
            BlockKind::Comment,
            "<!--\ncomment\n-->",
        ),
    ];

    for (record, kind, text) in cases {
        let editor = cx.new(|cx| {
            let mut editor = Editor::from_markdown(cx, String::new(), None);
            let block = Editor::new_block(cx, record.clone());
            editor.document.replace_roots(vec![block], cx);
            editor
        });

        cx.update(|window, cx| {
            editor.update(cx, |editor, cx| {
                let block = editor.document.visible_blocks()[0].entity.clone();
                block.update(cx, |block, block_cx| {
                    block.on_exit_code_block(&ExitCodeBlock, window, block_cx);
                });
            });
        });

        editor.update(cx, |editor, cx| {
            let visible = editor.document.visible_blocks();
            assert_eq!(visible.len(), 2);
            assert_eq!(visible[0].entity.read(cx).kind(), kind);
            assert_eq!(visible[0].entity.read(cx).display_text(), text);
            assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
            assert_eq!(visible[1].entity.read(cx).display_text(), "");
        });
    }
}

#[gpui::test]
async fn table_cell_enter_still_moves_to_next_row(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let markdown = ["| A | B |", "| --- | --- |", "| 1 | 2 |", "| 3 | 4 |"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    let mut next_cell_id = None;
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let table = editor.document.first_root().expect("table root").clone();
            let (cell, expected_next_cell_id) = {
                let table = table.read(cx);
                let runtime = table.table_runtime.as_ref().expect("table runtime");
                (runtime.rows[0][0].clone(), runtime.rows[1][0].entity_id())
            };
            next_cell_id = Some(expected_next_cell_id);
            cell.update(cx, |block, block_cx| {
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, _cx| {
        assert_eq!(editor.document.visible_blocks().len(), 1);
        assert_eq!(editor.pending_focus, next_cell_id);
    });
}

#[gpui::test]
async fn table_cell_exit_shortcut_inserts_sibling_after_table(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let markdown = ["> [!NOTE]", "> | A | B |", "> | --- | --- |", "> | 1 | 2 |"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let callout = editor.document.first_root().expect("callout root").clone();
            let table = callout
                .read(cx)
                .children
                .iter()
                .find(|child| child.read(cx).kind() == BlockKind::Table)
                .expect("nested table")
                .clone();
            let cell = table
                .read(cx)
                .table_runtime
                .as_ref()
                .expect("table runtime")
                .rows[0][0]
                .clone();
            cell.update(cx, |block, block_cx| {
                block.on_exit_code_block(&ExitCodeBlock, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let callout = editor.document.first_root().expect("callout root").clone();
        let children = callout.read(cx).children.clone();
        assert_eq!(children.len(), 2);
        assert_eq!(children[0].read(cx).kind(), BlockKind::Table);
        assert_eq!(children[1].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(children[1].read(cx).display_text(), "");
        assert_eq!(editor.pending_focus, Some(children[1].entity_id()));
    });
}

fn table_root(editor: &Editor, cx: &App) -> Entity<Block> {
    editor
        .document
        .visible_blocks()
        .iter()
        .map(|visible| visible.entity.clone())
        .find(|block| block.read(cx).kind() == BlockKind::Table)
        .expect("table root")
}

#[gpui::test]
async fn arrow_down_from_last_row_exits_table_to_following_block(cx: &mut TestAppContext) {
    let markdown = ["| A | B |", "| --- | --- |", "| 1 | 2 |", "", "after"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    editor.update(cx, |editor, cx| {
        let table = table_root(editor, cx);
        let cell = table
            .read(cx)
            .table_runtime
            .as_ref()
            .expect("table runtime")
            .rows
            .last()
            .and_then(|row| row.first())
            .cloned()
            .expect("last row cell");
        editor.on_block_event(
            cell,
            &BlockEvent::RequestTableCellMoveVertical { delta: 1 },
            cx,
        );

        let following = editor.document.visible_blocks()[1].entity.clone();
        assert_eq!(following.read(cx).display_text(), "after");
        assert_eq!(editor.pending_focus, Some(following.entity_id()));
    });
}

#[gpui::test]
async fn arrow_up_from_header_exits_table_to_preceding_block(cx: &mut TestAppContext) {
    let markdown = ["before", "", "| A | B |", "| --- | --- |", "| 1 | 2 |"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    editor.update(cx, |editor, cx| {
        let table = table_root(editor, cx);
        let cell = table
            .read(cx)
            .table_runtime
            .as_ref()
            .expect("table runtime")
            .header
            .first()
            .cloned()
            .expect("header cell");
        editor.on_block_event(
            cell,
            &BlockEvent::RequestTableCellMoveVertical { delta: -1 },
            cx,
        );

        let preceding = editor.document.visible_blocks()[0].entity.clone();
        assert_eq!(preceding.read(cx).display_text(), "before");
        assert_eq!(editor.pending_focus, Some(preceding.entity_id()));
    });
}

#[gpui::test]
async fn arrow_down_into_table_focuses_header_cell(cx: &mut TestAppContext) {
    let markdown = ["before", "", "| A | B |", "| --- | --- |", "| 1 | 2 |"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor
            .document
            .first_root()
            .expect("paragraph root")
            .clone();
        editor.on_block_event(
            paragraph,
            &BlockEvent::RequestFocusNext { preferred_x: None },
            cx,
        );

        let header_cell = table_root(editor, cx)
            .read(cx)
            .table_runtime
            .as_ref()
            .expect("table runtime")
            .header
            .first()
            .map(|cell| cell.entity_id());
        assert_eq!(editor.pending_focus, header_cell);
    });
}

#[gpui::test]
async fn arrow_up_into_table_focuses_last_row_cell(cx: &mut TestAppContext) {
    let markdown = ["| A | B |", "| --- | --- |", "| 1 | 2 |", "", "after"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor.document.visible_blocks()[1].entity.clone();
        assert_eq!(paragraph.read(cx).display_text(), "after");
        editor.on_block_event(
            paragraph,
            &BlockEvent::RequestFocusPrev { preferred_x: None },
            cx,
        );

        let last_row_cell = table_root(editor, cx)
            .read(cx)
            .table_runtime
            .as_ref()
            .expect("table runtime")
            .rows
            .last()
            .and_then(|row| row.first())
            .map(|cell| cell.entity_id());
        assert_eq!(editor.pending_focus, last_row_cell);
    });
}

#[gpui::test]
async fn block_up_from_table_cell_exits_to_preceding_block(cx: &mut TestAppContext) {
    let markdown = ["before", "", "| A | B |", "| --- | --- |", "| 1 | 2 |"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    editor.update(cx, |editor, cx| {
        // Start from a body cell, not the header, to confirm Block Up leaves
        // the whole table instead of stepping to the cell above.
        let cell = table_root(editor, cx)
            .read(cx)
            .table_runtime
            .as_ref()
            .expect("table runtime")
            .rows
            .last()
            .and_then(|row| row.first())
            .cloned()
            .expect("body cell");
        editor.on_block_event(cell, &BlockEvent::RequestBlockUp, cx);

        let preceding = editor.document.visible_blocks()[0].entity.clone();
        assert_eq!(preceding.read(cx).display_text(), "before");
        assert_eq!(editor.pending_focus, Some(preceding.entity_id()));
    });
}

#[gpui::test]
async fn block_down_into_table_focuses_header_cell(cx: &mut TestAppContext) {
    let markdown = ["before", "", "| A | B |", "| --- | --- |", "| 1 | 2 |"].join("\n");
    let editor = cx.new(|cx| Editor::from_markdown(cx, markdown, None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor
            .document
            .first_root()
            .expect("paragraph root")
            .clone();
        editor.on_block_event(paragraph, &BlockEvent::RequestBlockDown, cx);

        let header_cell = table_root(editor, cx)
            .read(cx)
            .table_runtime
            .as_ref()
            .expect("table runtime")
            .header
            .first()
            .map(|cell| cell.entity_id());
        assert_eq!(editor.pending_focus, header_cell);
    });
}

#[gpui::test]
async fn down_out_of_code_block_focuses_following_block(cx: &mut TestAppContext) {
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "```rust\nab\n```\n\nafter".to_string(), None));

    editor.update(cx, |editor, cx| {
        let code = editor.document.first_root().expect("code root").clone();
        assert!(code.read(cx).kind().is_code_block());
        // Down from the language field emits RequestFocusNext; with a block
        // below, focus lands there rather than creating anything.
        editor.on_block_event(
            code,
            &BlockEvent::RequestFocusNext { preferred_x: None },
            cx,
        );

        let following = editor.document.visible_blocks()[1].entity.clone();
        assert_eq!(following.read(cx).display_text(), "after");
        assert_eq!(editor.document.root_count(), 2);
        assert_eq!(editor.pending_focus, Some(following.entity_id()));
    });
}

#[gpui::test]
async fn down_out_of_trailing_code_block_creates_and_focuses_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "```rust\nab\n```".to_string(), None));

    editor.update(cx, |editor, cx| {
        let code = editor.document.first_root().expect("code root").clone();
        assert_eq!(editor.document.root_count(), 1);
        editor.on_block_event(
            code,
            &BlockEvent::RequestFocusNext { preferred_x: None },
            cx,
        );

        let roots = editor.document.root_blocks();
        assert_eq!(roots.len(), 2);
        assert_eq!(roots[1].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(roots[1].read(cx).display_text(), "");
        assert_eq!(editor.pending_focus, Some(roots[1].entity_id()));
    });
}

#[gpui::test]
async fn down_at_end_of_trailing_paragraph_creates_nothing(cx: &mut TestAppContext) {
    // Regression guard: ordinary text blocks must not sprout a paragraph.
    let editor = cx.new(|cx| Editor::from_markdown(cx, "hello".to_string(), None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor.document.first_root().expect("paragraph").clone();
        editor.on_block_event(
            paragraph,
            &BlockEvent::RequestFocusNext { preferred_x: None },
            cx,
        );

        // No trailing paragraph is invented for an ordinary text block.
        assert_eq!(editor.document.root_count(), 1);
    });
}

#[gpui::test]
async fn structural_paste_of_table_renders_native_table(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain(String::new()),
                lines: vec![
                    "| A | B |".to_string(),
                    "| --- | --- |".to_string(),
                    "| 1 | 2 |".to_string(),
                ],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: false,
            },
            cx,
        );

        // The header row must survive: previously the first pasted line was
        // folded into the paragraph, leaving the alignment row to masquerade
        // as the header. The empty paste target is also dropped, and a
        // trailing paragraph is added so the document does not end on the
        // table with no line below it.
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        let table = visible[0].entity.read(cx);
        assert_eq!(table.kind(), BlockKind::Table);
        let data = table.record.table.as_ref().expect("table data");
        assert_eq!(data.header[0].serialize_markdown(), "A");
        assert_eq!(data.header[1].serialize_markdown(), "B");
        assert_eq!(data.rows.len(), 1);
        assert_eq!(data.rows[0][0].serialize_markdown(), "1");
        assert_eq!(data.rows[0][1].serialize_markdown(), "2");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn structural_paste_of_code_block_renders_native_code_block(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain(String::new()),
                lines: vec![
                    "```rust".to_string(),
                    "fn main() {}".to_string(),
                    "```".to_string(),
                ],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: false,
            },
            cx,
        );

        // The fence is structural, so the whole paste goes through the block
        // importer rather than the plain-text path: the opening ```rust line is
        // no longer folded into a paragraph, and the empty paste target is
        // dropped. A trailing paragraph is added so the document does not end
        // on the code block with no line below it.
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        let code = visible[0].entity.read(cx);
        assert_eq!(
            code.kind(),
            BlockKind::CodeBlock {
                language: Some("rust".into())
            }
        );
        assert_eq!(code.display_text(), "fn main() {}");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(
            editor.document.markdown_text(cx),
            "```rust\nfn main() {}\n```\n\n"
        );
    });
}

#[gpui::test]
async fn structural_paste_of_table_preserves_surrounding_text(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "beforeafter".into(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain("before"),
                lines: vec![
                    "| A | B |".to_string(),
                    "| --- | --- |".to_string(),
                    "| 1 | 2 |".to_string(),
                ],
                trailing: InlineTextTree::plain("after"),
                split_physical_lines: false,
            },
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0].entity.read(cx).display_text(), "before");

        let table = visible[1].entity.read(cx);
        assert_eq!(table.kind(), BlockKind::Table);
        let data = table.record.table.as_ref().expect("table data");
        assert_eq!(data.header[0].serialize_markdown(), "A");
        assert_eq!(data.rows[0][0].serialize_markdown(), "1");

        assert_eq!(visible[2].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[2].entity.read(cx).display_text(), "after");
    });
}

#[gpui::test]
async fn structural_paste_of_code_block_preserves_surrounding_text(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "beforeafter".into(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain("before"),
                lines: vec![
                    "```rust".to_string(),
                    "fn main() {}".to_string(),
                    "```".to_string(),
                ],
                trailing: InlineTextTree::plain("after"),
                split_physical_lines: false,
            },
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0].entity.read(cx).display_text(), "before");
        assert_eq!(
            visible[1].entity.read(cx).kind(),
            BlockKind::CodeBlock {
                language: Some("rust".into())
            }
        );
        assert_eq!(visible[1].entity.read(cx).display_text(), "fn main() {}");
        assert_eq!(visible[2].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[2].entity.read(cx).display_text(), "after");
        // Text already follows the code block, so no extra trailing
        // paragraph is added mid-document.
    });
}

#[gpui::test]
async fn structural_paste_at_document_end_adds_one_trailing_paragraph(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "intro".into(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        block.update(cx, |block, _cx| {
            block.selected_range = block.visible_len()..block.visible_len();
        });
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain("intro"),
                lines: vec!["***".to_string()],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: false,
            },
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(visible[0].entity.read(cx).display_text(), "intro");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Separator);
        assert_eq!(visible[2].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[2].entity.read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn structural_paste_of_quote_at_document_end_adds_trailing_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "intro".into(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        block.update(cx, |block, _cx| {
            block.selected_range = block.visible_len()..block.visible_len();
        });
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain("intro"),
                lines: vec!["> quoted".to_string()],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: false,
            },
            cx,
        );

        // The quote container cannot hold the caret below it, so a trailing
        // paragraph is added even though quote normalization re-parses the
        // whole document on the way.
        let roots = editor.document.root_blocks();
        assert_eq!(roots.len(), 3);
        assert_eq!(roots[0].read(cx).display_text(), "intro");
        assert_eq!(roots[1].read(cx).kind(), BlockKind::Quote);
        assert_eq!(roots[2].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(roots[2].read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn structural_paste_of_callout_at_document_end_adds_trailing_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "intro".into(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        block.update(cx, |block, _cx| {
            block.selected_range = block.visible_len()..block.visible_len();
        });
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain("intro"),
                lines: vec!["> [!NOTE]".to_string(), "> body".to_string()],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: false,
            },
            cx,
        );

        let roots = editor.document.root_blocks();
        assert_eq!(roots.len(), 3);
        assert_eq!(
            roots[1].read(cx).kind(),
            BlockKind::Callout(CalloutVariant::Note)
        );
        assert_eq!(roots[2].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(roots[2].read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn structural_paste_of_footnote_definition_at_document_end_adds_trailing_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "intro".into(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        block.update(cx, |block, _cx| {
            block.selected_range = block.visible_len()..block.visible_len();
        });
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain("intro"),
                lines: vec!["[^note]: definition body".to_string()],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: false,
            },
            cx,
        );

        let roots = editor.document.root_blocks();
        assert_eq!(roots.len(), 3);
        assert_eq!(roots[1].read(cx).kind(), BlockKind::FootnoteDefinition);
        assert_eq!(roots[2].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(roots[2].read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn structural_paste_of_standalone_image_at_document_end_adds_trailing_paragraph(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "intro".into(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        block.update(cx, |block, _cx| {
            block.selected_range = block.visible_len()..block.visible_len();
        });
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain("intro"),
                lines: vec!["![alt](pic.png)".to_string()],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: false,
            },
            cx,
        );

        // A lone image renders as a self-contained widget, so it gets the
        // same trailing paragraph even though it is a paragraph block.
        let roots = editor.document.root_blocks();
        assert_eq!(roots.len(), 3);
        assert!(roots[1].read(cx).renders_as_standalone_image());
        assert_eq!(roots[2].read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(roots[2].read(cx).display_text(), "");
    });
}

#[gpui::test]
async fn plain_multiline_paste_with_leading_inline_html_splits_physical_lines(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain(String::new()),
                lines: vec![
                    "<sub>2</sub>".to_string(),
                    "<sup>n</sup>".to_string(),
                    "<span style=\"color:red\">x</span>".to_string(),
                ],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: true,
            },
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        // EXP-261 vendoring: sup/sub have no GFM representation and stay
        // literal text.
        assert_eq!(visible[0].entity.read(cx).display_text(), "<sub>2</sub>");
        assert_eq!(visible[1].entity.read(cx).display_text(), "<sup>n</sup>");
        assert_eq!(visible[2].entity.read(cx).display_text(), "x");
        assert_eq!(
            editor.document.markdown_text(cx),
            "<sub>2</sub>\n\n<sup>n</sup>\n\n<span style=\"color: rgba(255,0,0,1.000);\">x</span>"
        );
    });
}

#[gpui::test]
async fn plain_paste_preserves_tibetan_spaces(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));
    let tibetan = "༄༅།།དཔལ་ལྡན་རྩ་བའི་བླ་མ་རིན་པོ་ཆེ།། བདག་གི་སྤྱི་བོར་པདྨའི་གདན་བཞུགས་ནས།། ";

    editor.update(cx, |editor, cx| {
        let block = editor.document.visible_blocks()[0].entity.clone();
        editor.on_block_event(
            block,
            &BlockEvent::RequestPasteMultiline {
                leading: InlineTextTree::plain(String::new()),
                lines: vec![tibetan.to_string()],
                trailing: InlineTextTree::plain(String::new()),
                split_physical_lines: true,
            },
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).display_text(), tibetan);
        assert!(visible[0].entity.read(cx).display_text().contains("།། བདག"));
        assert!(visible[0].entity.read(cx).display_text().ends_with(' '));
        assert_eq!(editor.document.markdown_text(cx), tibetan);
    });
}

#[gpui::test]
async fn nested_list_item_backspace_downgrades_to_direct_list_child(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "- a\n  - b".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let nested = editor.document.visible_blocks()[1].entity.clone();
            nested.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "b");
        assert_eq!(visible[1].entity.read(cx).render_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "- a\n\n  b");
    });
}

#[gpui::test]
async fn empty_nested_list_item_backspace_twice_exits_to_outer_paragraph(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "- a\n  - ".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let nested = editor.document.visible_blocks()[1].entity.clone();
            nested.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.read(cx).render_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "- a\n  ");
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let child = editor.document.visible_blocks()[1].entity.clone();
            child.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.read(cx).render_depth, 0);
        assert_eq!(editor.document.markdown_text(cx), "- a\n\n");
    });
}

#[gpui::test]
async fn nested_list_item_downgrade_hoists_children_after_paragraph(cx: &mut TestAppContext) {
    let editor =
        cx.new(|cx| Editor::from_markdown(cx, "- a\n  - b\n    - c\n  - d".to_string(), None));

    editor.update(cx, |editor, cx| {
        let nested = editor.document.visible_blocks()[1].entity.clone();
        editor.on_block_event(
            nested,
            &BlockEvent::RequestDowngradeNestedListItemToChildParagraph,
            cx,
        );

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 4);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "b");
        assert_eq!(visible[1].entity.read(cx).render_depth, 1);
        assert_eq!(
            visible[2].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[2].entity.read(cx).display_text(), "c");
        assert_eq!(visible[2].entity.read(cx).render_depth, 1);
        assert_eq!(
            visible[3].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[3].entity.read(cx).display_text(), "d");
        assert_eq!(visible[3].entity.read(cx).render_depth, 1);
        assert_eq!(
            editor.document.markdown_text(cx),
            "- a\n\n  b\n  - c\n  - d"
        );
    });
}

#[gpui::test]
async fn nested_numbered_and_task_items_backspace_downgrade_to_list_child(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();

    let numbered = cx.new(|cx| Editor::from_markdown(cx, "1. a\n  1. b".to_string(), None));
    cx.update(|window, cx| {
        numbered.update(cx, |editor, cx| {
            let nested = editor.document.visible_blocks()[1].entity.clone();
            nested.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });
    numbered.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "b");
        assert_eq!(visible[1].entity.read(cx).render_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "1. a\n\n  b");
    });

    let task = cx.new(|cx| Editor::from_markdown(cx, "- [ ] a\n  - [ ] b".to_string(), None));
    cx.update(|window, cx| {
        task.update(cx, |editor, cx| {
            let nested = editor.document.visible_blocks()[1].entity.clone();
            nested.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });
    task.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "b");
        assert_eq!(visible[1].entity.read(cx).render_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "- [ ] a\n\n  b");
    });
}

#[gpui::test]
async fn request_quote_break_creates_nested_leaf_quote_group(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> outer\n>> inner".to_string(), None));

    editor.update(cx, |editor, cx| {
        let nested_quote = editor.document.visible_blocks()[1].entity.clone();
        editor.on_block_event(nested_quote, &BlockEvent::RequestQuoteBreak, cx);

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 4);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "outer");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[1].entity.read(cx).display_text(), "inner");
        assert_eq!(visible[1].entity.read(cx).quote_depth, 2);
        assert_eq!(visible[2].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[2].entity.read(cx).display_text(), "");
        assert_eq!(visible[2].entity.read(cx).quote_depth, 1);
        assert_eq!(visible[3].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[3].entity.read(cx).display_text(), "");
        assert_eq!(visible[3].entity.read(cx).quote_depth, 2);
        assert_eq!(
            editor.document.markdown_text(cx),
            "> outer\n> > inner\n> \n> > "
        );
        assert_eq!(editor.pending_focus, Some(visible[3].entity.entity_id()));
    });
}

#[gpui::test]
async fn imported_leaf_quote_backspace_twice_downgrades_to_text_block(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> a".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let quote = editor.document.first_root().expect("root quote").clone();
            quote.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "");
        assert_eq!(visible[0].entity.read(cx).quote_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "> ");
    });

    let empty_quote_id = editor.update(cx, |editor, _cx| {
        editor
            .document
            .first_root()
            .expect("empty quote")
            .entity_id()
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let quote = editor.document.first_root().expect("empty quote").clone();
            quote.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[0].entity.read(cx).display_text(), "");
        assert_eq!(visible[0].entity.read(cx).quote_depth, 0);
        assert_eq!(visible[0].entity.entity_id(), empty_quote_id);
        assert_eq!(editor.document.markdown_text(cx), "");
    });
}

#[gpui::test]
async fn shortcut_created_leaf_quote_backspace_twice_downgrades_to_text_block(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, String::new(), None));

    editor.update(cx, |editor, cx| {
        let paragraph = editor
            .document
            .first_root()
            .expect("root paragraph")
            .clone();
        paragraph.update(cx, |block, cx| {
            block.prepare_undo_capture(crate::components::UndoCaptureKind::CoalescibleText, cx);
            block.replace_text_in_visible_range(0..0, "> ", None, false, cx);
            block.replace_text_in_visible_range(0..0, "a", None, false, cx);
        });
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let quote = editor
                .document
                .first_root()
                .expect("shortcut quote")
                .clone();
            quote.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let quote = editor.document.first_root().expect("empty shortcut quote");
        assert_eq!(quote.read(cx).kind(), BlockKind::Quote);
        assert_eq!(quote.read(cx).display_text(), "");
        assert_eq!(quote.read(cx).quote_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "> ");
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let quote = editor
                .document
                .first_root()
                .expect("empty shortcut quote")
                .clone();
            quote.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let paragraph = editor
            .document
            .first_root()
            .expect("text block after downgrade");
        assert_eq!(paragraph.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(paragraph.read(cx).display_text(), "");
        assert_eq!(editor.document.markdown_text(cx), "");
    });
}

#[gpui::test]
async fn root_quote_break_then_backspace_keeps_text_block_slot_after_group(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> side\n>\n> 1234".to_string(), None));

    let new_leaf_id = editor.update(cx, |editor, cx| {
        let quote = editor.document.first_root().expect("group quote").clone();
        editor.on_block_event(quote, &BlockEvent::RequestQuoteBreak, cx);
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        visible[1].entity.entity_id()
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let new_leaf = editor.document.visible_blocks()[1].entity.clone();
            new_leaf.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "side\n\n1234");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.entity_id(), new_leaf_id);
        assert_eq!(visible[1].entity.read(cx).quote_depth, 0);
        assert_eq!(editor.document.markdown_text(cx), "> side\n> \n> 1234\n\n");
    });
}

#[gpui::test]
async fn empty_callout_body_backspace_downgrades_parent_to_quote(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> [!NOTE]\n> ".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let body = editor.document.visible_blocks()[1].entity.clone();
            body.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "[!NOTE]");
        assert_eq!(editor.document.markdown_text(cx), "> \\[!NOTE]");
    });
}

#[gpui::test]
async fn callout_exit_break_creates_plain_text_block(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> [!TIP]\n> body".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let body = editor.document.visible_blocks()[1].entity.clone();
            body.update(cx, |block, block_cx| {
                block.on_exit_code_block(&ExitCodeBlock, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 3);
        assert_eq!(
            visible[0].entity.read(cx).kind(),
            BlockKind::Callout(CalloutVariant::Tip)
        );
        assert_eq!(visible[2].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[2].entity.read(cx).display_text(), "");
        assert_eq!(visible[2].entity.read(cx).quote_depth, 0);
        assert_eq!(editor.document.markdown_text(cx), "> [!TIP]\n> body\n\n");
        assert_eq!(editor.pending_focus, Some(visible[2].entity.entity_id()));
    });
}

#[gpui::test]
async fn delete_on_empty_leaf_quote_downgrades_to_text_block(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> ".to_string(), None));

    let empty_quote_id = editor.update(cx, |editor, _cx| {
        editor
            .document
            .first_root()
            .expect("empty quote")
            .entity_id()
    });

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let quote = editor.document.first_root().expect("empty quote").clone();
            quote.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete(&Delete, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[0].entity.read(cx).display_text(), "");
        assert_eq!(visible[0].entity.entity_id(), empty_quote_id);
        assert_eq!(editor.document.markdown_text(cx), "");
    });
}

#[gpui::test]
async fn quote_container_with_children_does_not_collapse_from_leaf_exit_path(
    cx: &mut TestAppContext,
) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, ">\n> - item".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let quote = editor
                .document
                .first_root()
                .expect("container quote")
                .clone();
            quote.update(cx, |block, block_cx| {
                block.move_to(0, block_cx);
                block.on_delete_back(&DeleteBack, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "");
        assert_eq!(visible[0].entity.read(cx).quote_depth, 1);
        assert!(!visible[0].entity.read(cx).children.is_empty());
        assert_eq!(
            visible[1].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(editor.document.markdown_text(cx), "> - item");
    });
}

#[gpui::test]
async fn quote_newline_inside_title_stays_in_one_source_authoritative_group(
    cx: &mut TestAppContext,
) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> firstsecond".to_string(), None));

    editor.update(cx, |editor, cx| {
        let quote = editor.document.first_root().expect("root quote").clone();
        quote.update(cx, |block, cx| {
            block.prepare_undo_capture(crate::components::UndoCaptureKind::NonCoalescible, cx);
            block.replace_text_in_visible_range(5..5, "\n", None, false, cx);
        });

        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "first\nsecond");
        assert_eq!(editor.document.markdown_text(cx), "> first\n> second");
    });
}

#[gpui::test]
async fn root_quote_enter_stays_in_same_group(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> first".to_string(), None));

    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let quote = editor.document.first_root().expect("root quote").clone();
            quote.update(cx, |block, block_cx| {
                block.move_to(block.visible_len(), block_cx);
            });
            quote.update(cx, |block, block_cx| {
                block.on_newline(&Newline, window, block_cx);
            });
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "first");
        assert_eq!(visible[1].entity.read(cx).kind(), BlockKind::Paragraph);
        assert_eq!(visible[1].entity.read(cx).display_text(), "");
        assert_eq!(visible[1].entity.read(cx).quote_depth, 1);
        assert_eq!(editor.document.markdown_text(cx), "> first\n> ");
    });
}

#[gpui::test]
async fn multiline_edit_inside_quote_reparses_into_child_blocks(cx: &mut TestAppContext) {
    let editor = cx.new(|cx| Editor::from_markdown(cx, "> first".to_string(), None));

    editor.update(cx, |editor, cx| {
        let quote = editor.document.first_root().expect("root quote").clone();
        quote.update(cx, |block, cx| {
            block.prepare_undo_capture(crate::components::UndoCaptureKind::NonCoalescible, cx);
            block.replace_text_in_visible_range(5..5, "\n- item", None, false, cx);
        });
    });

    editor.update(cx, |editor, cx| {
        let visible = editor.document.visible_blocks();
        assert_eq!(visible.len(), 2);
        assert_eq!(visible[0].entity.read(cx).kind(), BlockKind::Quote);
        assert_eq!(visible[0].entity.read(cx).display_text(), "first");
        assert_eq!(
            visible[1].entity.read(cx).kind(),
            BlockKind::BulletedListItem
        );
        assert_eq!(visible[1].entity.read(cx).display_text(), "item");
        assert_eq!(editor.document.markdown_text(cx), "> first\n> - item");
    });
}
