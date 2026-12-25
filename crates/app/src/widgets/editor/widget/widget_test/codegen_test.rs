//! Java code generation end to end (`codegen.rs`): getter/setter accessors, constructor/toString/equals generation, and Override Method.

use super::super::*;
use super::common_test::*;
use fg_core::Language;
use fg_i18n::{msg, t};

use std::path::Path;

use std::rc::Rc;

use crate::widgets::editor::widget::type_lookup::{KnownTypes, TypeLookup};

#[test]
fn ctrl_shift_g_generates_getter_and_setter_at_the_cursor() {
    let (_dir, mut doc) = open_fixture("public class Foo {\n    private int x;\n}\n", "Foo.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());

    // A fresh widget's default cursor sits at char 0 — irrelevant here:
    // accessor generation offers every class in the file
    // (`syntax::types_with_fields`), wherever the cursor is.
    focused_frame(&mut doc, &mut parser, vec![command_shift_key_event(egui::Key::G)]);

    let text = doc.buffer.to_string();
    assert!(text.contains("public int getX() {\n        return this.x;\n    }"));
    assert!(text.contains("public void setX(int x) {\n        this.x = x;\n    }"));
}

#[test]
fn ctrl_shift_g_is_a_no_op_for_kotlin_files_but_reports_why() {
    // The extension that owns Kotlin generates no code for it (its
    // `val`/`var` properties already are getters/setters), so the command
    // does nothing for a Kotlin file — but must say so via `last_error`
    // rather than silently doing nothing.
    let (_dir, mut doc) = open_fixture("class Foo(val x: Int)\n", "Foo.kt");
    let mut parser = parsed(Language::Kotlin, &doc.buffer.to_string());
    let before = doc.buffer.to_string();

    let last_error = focused_frame_with_generate_request(
        &mut doc,
        &mut parser,
        None,
        &mut None,
        vec![command_shift_key_event(egui::Key::G)],
    );

    assert_eq!(doc.buffer.to_string(), before);
    assert_eq!(last_error.as_deref(), Some(t().errors.accessors_unsupported));
}

#[test]
fn ctrl_shift_g_on_a_fieldless_class_is_a_no_op_but_reports_why() {
    let (_dir, mut doc) = open_fixture("public class Empty {\n}\n", "Empty.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    let before = doc.buffer.to_string();

    let last_error = focused_frame_with_generate_request(
        &mut doc,
        &mut parser,
        None,
        &mut None,
        vec![command_shift_key_event(egui::Key::G)],
    );

    assert_eq!(doc.buffer.to_string(), before);
    assert_eq!(last_error.as_deref(), Some(t().errors.no_class_fields));
}

#[test]
fn tools_menu_generate_getters_inserts_only_a_getter() {
    let (_dir, mut doc) = open_fixture("public class Foo {\n    private int x;\n}\n", "Foo.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());

    let last_error =
        focused_frame_with_generate_request(&mut doc, &mut parser, Some(AccessorKind::Getters), &mut None, vec![]);

    assert_eq!(last_error, None);
    let text = doc.buffer.to_string();
    assert!(text.contains("getX"));
    assert!(!text.contains("setX"));
}

#[test]
fn tools_menu_generate_setters_inserts_only_a_setter() {
    let (_dir, mut doc) = open_fixture("public class Foo {\n    private int x;\n}\n", "Foo.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());

    let last_error =
        focused_frame_with_generate_request(&mut doc, &mut parser, Some(AccessorKind::Setters), &mut None, vec![]);

    assert_eq!(last_error, None);
    let text = doc.buffer.to_string();
    assert!(!text.contains("getX"));
    assert!(text.contains("setX"));
}

#[test]
fn tools_menu_generate_setters_on_an_all_final_class_reports_why() {
    let (_dir, mut doc) = open_fixture("public class Foo {\n    private final int x;\n}\n", "Foo.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    let before = doc.buffer.to_string();

    let last_error =
        focused_frame_with_generate_request(&mut doc, &mut parser, Some(AccessorKind::Setters), &mut None, vec![]);

    assert_eq!(doc.buffer.to_string(), before);
    assert_eq!(last_error.as_deref(), Some(t().errors.every_field_is_final));
}

#[test]
fn tools_menu_generate_getters_on_a_multi_class_file_opens_the_picker_instead_of_generating() {
    let (_dir, mut doc) = open_fixture(
        "class Foo {\n    private int x;\n}\nclass Bar {\n    private int y;\n}\n",
        "Foo.java",
    );
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    let before = doc.buffer.to_string();
    let mut generate_dialog = None;

    let last_error = focused_frame_with_generate_request(
        &mut doc,
        &mut parser,
        Some(AccessorKind::Getters),
        &mut generate_dialog,
        vec![],
    );

    assert_eq!(last_error, None);
    assert_eq!(
        doc.buffer.to_string(),
        before,
        "nothing should be inserted until the picker's Generate is clicked"
    );
    let dialog = generate_dialog.expect("multiple eligible classes should open the picker");
    assert_eq!(
        dialog.classes().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        vec!["Foo", "Bar"]
    );
}

#[test]
fn tools_menu_generate_constructor_inserts_immediately_for_a_single_eligible_class() {
    let (_dir, mut doc) = open_fixture("public class Foo {\n    private int x;\n}\n", "Foo.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());

    let last_error = focused_frame_with_generate_method_request(
        &mut doc,
        &mut parser,
        Some(GenerateMethodKind::Constructor),
        &mut None,
    );

    assert_eq!(last_error, None);
    assert!(doc.buffer.to_string().contains("public Foo(int x)"));
}

#[test]
fn tools_menu_generate_to_string_inserts_immediately_for_a_single_eligible_class() {
    let (_dir, mut doc) = open_fixture("public class Foo {\n    private int x;\n}\n", "Foo.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());

    let last_error = focused_frame_with_generate_method_request(
        &mut doc,
        &mut parser,
        Some(GenerateMethodKind::ToString),
        &mut None,
    );

    assert_eq!(last_error, None);
    assert!(doc.buffer.to_string().contains("public String toString()"));
}

#[test]
fn tools_menu_generate_equals_and_hash_code_inserts_both_together() {
    let (_dir, mut doc) = open_fixture("public class Foo {\n    private int x;\n}\n", "Foo.java");
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());

    let last_error = focused_frame_with_generate_method_request(
        &mut doc,
        &mut parser,
        Some(GenerateMethodKind::EqualsAndHashCode),
        &mut None,
    );

    assert_eq!(last_error, None);
    let text = doc.buffer.to_string();
    assert!(text.contains("public boolean equals(Object o)"));
    assert!(text.contains("public int hashCode()"));
}

#[test]
fn generate_method_request_on_a_kotlin_file_reports_why() {
    let (_dir, mut doc) = open_fixture("class Foo(val x: Int)\n", "Foo.kt");
    let mut parser = parsed(Language::Kotlin, &doc.buffer.to_string());
    let before = doc.buffer.to_string();

    let last_error = focused_frame_with_generate_method_request(
        &mut doc,
        &mut parser,
        Some(GenerateMethodKind::Constructor),
        &mut None,
    );

    assert_eq!(doc.buffer.to_string(), before);
    assert_eq!(last_error.as_deref(), Some(t().errors.generate_unsupported));
}

#[test]
fn generate_method_request_on_a_multi_class_file_opens_the_picker_instead_of_generating() {
    let (_dir, mut doc) = open_fixture(
        "class Foo {\n    private int x;\n}\nclass Bar {\n    private int y;\n}\n",
        "Foo.java",
    );
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    let before = doc.buffer.to_string();
    let mut generate_method_dialog = None;

    let last_error = focused_frame_with_generate_method_request(
        &mut doc,
        &mut parser,
        Some(GenerateMethodKind::ToString),
        &mut generate_method_dialog,
    );

    assert_eq!(last_error, None);
    assert_eq!(
        doc.buffer.to_string(),
        before,
        "nothing should be inserted until the picker's Generate is clicked"
    );
    let dialog = generate_method_dialog.expect("multiple eligible classes should open the picker");
    assert_eq!(
        dialog.classes().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
        vec!["Foo", "Bar"]
    );
}

#[test]
fn override_method_finds_an_inherited_method_via_the_project_tree() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.java"),
        "public class Base<T> {\n    public T run(T given) {\n    }\n}\n",
    )
    .unwrap();
    let foo_path = dir.path().join("Foo.java");
    std::fs::write(&foo_path, "import java.time.LocalDate;\npublic class Foo extends Base<LocalDate> {\n}\n").unwrap();

    let mut doc = Document::open(foo_path, test_support::languages()).unwrap();
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let id = egui::Id::new(doc.path.to_string_lossy().into_owned());
    let cursor = doc.buffer.to_string().find('{').unwrap() + 1; // inside Foo's body

    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            &mut doc,
            &mut parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            IndentSettings::default(),
            ViewSettings::default(),
            None,
            &mut None,
            None,
            &mut None,
            Some(&project),
            false,
            &mut None,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests::default(),
            &mut None,
            &mut Vec::new(),
            &mut None,
            &UserTemplates::default(),
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut crate::lsp_state::LspState::default(),
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            &crate::debug_state::DebugState::default(),
            &fg_core::SaveOptions::default(),
            &mut None,
            &mut None,
        );
    });
    text_area::set_caret(
        &ctx,
        id,
        Caret {
            primary: cursor,
            anchor: cursor,
        },
    );

    let mut override_method_dialog = None;
    let mut last_error = None;
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            &mut doc,
            &mut parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            IndentSettings::default(),
            ViewSettings::default(),
            None,
            &mut None,
            None,
            &mut None,
            Some(&project),
            true,
            &mut override_method_dialog,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests::default(),
            &mut last_error,
            &mut Vec::new(),
            &mut None,
            &UserTemplates::default(),
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut crate::lsp_state::LspState::default(),
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            &crate::debug_state::DebugState::default(),
            &fg_core::SaveOptions::default(),
            &mut None,
            &mut None,
        );
    });

    assert_eq!(last_error, None);
    let dialog = override_method_dialog.expect("Base.run() should be found as an overridable method");
    assert_eq!(dialog.methods().len(), 1);
    let run = &dialog.methods()[0];
    assert_eq!(run.name, "run");
    // As the class that overrides it writes them.
    assert_eq!((run.type_text.as_str(), run.params[0].0.as_str()), ("LocalDate", "LocalDate"));
}

#[test]
fn override_method_excludes_a_method_the_current_class_already_overrides() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Base.java"),
        "public class Base {\n    public void run() {\n    }\n    public void stop() {\n    }\n}\n",
    )
    .unwrap();
    let foo_path = dir.path().join("Foo.java");
    let foo_source = "public class Foo extends Base {\n    public void run() {\n    }\n}\n";
    std::fs::write(&foo_path, foo_source).unwrap();

    let mut doc = Document::open(foo_path, test_support::languages()).unwrap();
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let id = egui::Id::new(doc.path.to_string_lossy().into_owned());
    let cursor = foo_source.find('{').unwrap() + 1;

    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            &mut doc,
            &mut parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            IndentSettings::default(),
            ViewSettings::default(),
            None,
            &mut None,
            None,
            &mut None,
            Some(&project),
            false,
            &mut None,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests::default(),
            &mut None,
            &mut Vec::new(),
            &mut None,
            &UserTemplates::default(),
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut crate::lsp_state::LspState::default(),
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            &crate::debug_state::DebugState::default(),
            &fg_core::SaveOptions::default(),
            &mut None,
            &mut None,
        );
    });
    text_area::set_caret(
        &ctx,
        id,
        Caret {
            primary: cursor,
            anchor: cursor,
        },
    );

    let mut override_method_dialog = None;
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            &mut doc,
            &mut parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            IndentSettings::default(),
            ViewSettings::default(),
            None,
            &mut None,
            None,
            &mut None,
            Some(&project),
            true,
            &mut override_method_dialog,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests::default(),
            &mut None,
            &mut Vec::new(),
            &mut None,
            &UserTemplates::default(),
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut crate::lsp_state::LspState::default(),
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            &crate::debug_state::DebugState::default(),
            &fg_core::SaveOptions::default(),
            &mut None,
            &mut None,
        );
    });

    let dialog = override_method_dialog.expect("stop() should still be offered");
    assert_eq!(dialog.methods().len(), 1);
    assert_eq!(dialog.methods()[0].name, "stop");
}

#[test]
fn override_method_on_a_superclass_not_found_in_the_project_reports_why() {
    let dir = tempfile::tempdir().unwrap();
    let foo_path = dir.path().join("Foo.java");
    let foo_source = "public class Foo extends SomeLibraryClass {\n}\n";
    std::fs::write(&foo_path, foo_source).unwrap();

    let mut doc = Document::open(foo_path, test_support::languages()).unwrap();
    let mut parser = parsed(Language::Java, &doc.buffer.to_string());
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let ctx = egui::Context::default();
    ctx.set_fonts(egui::FontDefinitions::empty());
    let id = egui::Id::new(doc.path.to_string_lossy().into_owned());
    let cursor = foo_source.find('{').unwrap() + 1;

    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            &mut doc,
            &mut parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            IndentSettings::default(),
            ViewSettings::default(),
            None,
            &mut None,
            None,
            &mut None,
            Some(&project),
            false,
            &mut None,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests::default(),
            &mut None,
            &mut Vec::new(),
            &mut None,
            &UserTemplates::default(),
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut crate::lsp_state::LspState::default(),
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            &crate::debug_state::DebugState::default(),
            &fg_core::SaveOptions::default(),
            &mut None,
            &mut None,
        );
    });
    text_area::set_caret(
        &ctx,
        id,
        Caret {
            primary: cursor,
            anchor: cursor,
        },
    );

    let mut override_method_dialog = None;
    let mut last_error = None;
    let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.memory_mut(|mem| mem.request_focus(id));
        show(
            ui,
            &mut doc,
            &mut parser,
            0, // pane (Track 11)
            EditorFont::Default,
            14.0,
            IndentSettings::default(),
            ViewSettings::default(),
            None,
            &mut None,
            None,
            &mut None,
            Some(&project),
            true,
            &mut override_method_dialog,
            &mut None,
            &mut HoverState::default(),
            &mut ParameterInfoState::default(),
            &mut GotoDefinitionState::default(),
            &mut PeekState::default(),
            EditorRequests::default(),
            &mut last_error,
            &mut Vec::new(),
            &mut None,
            &UserTemplates::default(),
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut crate::lsp_state::LspState::default(),
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            &crate::debug_state::DebugState::default(),
            &fg_core::SaveOptions::default(),
            &mut None,
            &mut None,
        );
    });

    assert!(override_method_dialog.is_none());
    assert_eq!(last_error, Some(msg::superclass_not_in_project("SomeLibraryClass")));
}

/// Of a Kotlin class, of what that extends, and of an interface next to it, all
/// in files of the project, then of a library's.
#[test]
fn override_method_offers_what_every_supertype_leaves_open() {
    struct Library;
    impl fg_extension::TypeLibrary for Library {
        fn has_type(&self, type_name: &str) -> bool {
            type_name.split('<').next() == Some("org.lib.Handler")
        }
        fn members(&self, _: &str, _: &str, view: fg_extension::MemberView) -> Option<Vec<fg_extension::TypeMember>> {
            let method = |name: &str, is_common| fg_extension::TypeMember {
                name: name.to_string(),
                kind: fg_extension::MemberKind::Method,
                type_text: "void".to_string(),
                params: Vec::new(),
                read_only: false,
                is_common,
                lambda: None,
            };
            (view == fg_extension::MemberView::Overridable).then(|| vec![method("handle", false), method("run", false), method("toString", true)])
        }
        fn member_type(&self, _: &str, _: &str, _: &fg_extension::MemberStep) -> Option<(String, fg_extension::MemberView)> {
            None
        }
    }
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Base.kt", "package shop\nabstract class Base : Root() {\n    open fun run() {}\n    fun fixed() {}\n    final override fun close() {}\n}\n"),
        ("Root.java", "package shop;\npublic abstract class Root {\n    public void close() {}\n    public abstract int count();\n    void done() {}\n}\n"),
        ("Named.java", "package shop;\ninterface Named<T> {\n    T name();\n    default void fixed() {}\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let source = "package shop;\nimport org.lib.Handler;\nclass Shop extends Base implements Named<Order>, Handler {\n    public final void done() {}\n}\nclass Alone extends Unknown {}\n";
    let mut parser = IncrementalParser::new(Language::Java).unwrap();
    let edited = Rc::new(ParsedFile { language: Language::Java, tree: parser.parse(source).clone(), source: source.to_string() });
    let free_members = crate::free_members::FreeMembers::default();
    let known = KnownTypes { project: Some(&project), library: Some(&Library), free_members: &free_members, path: Path::new("") };
    let overridable = |type_name: &str| {
        let methods = TypeLookup::new(Language::Java, known, edited.clone()).overridable(type_name)?;
        Some(methods.into_iter().map(|(method, is_the_projects)| (format!("{} {}", method.type_text, method.name), is_the_projects)).collect::<Vec<_>>())
    };

    let expected = [("void run", true), ("Order name", true), ("int count", true), ("void handle", false)];
    assert_eq!(overridable("Shop").unwrap(), expected.map(|(method, is_the_projects)| (method.to_string(), is_the_projects)));
    assert_eq!(overridable("Alone"), None);
}
