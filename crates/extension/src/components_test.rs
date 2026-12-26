use super::*;

fn named(name: &str) -> NamedType {
    let (name, arguments) = name.trim_end_matches('>').split_once('<').unwrap_or((name, ""));
    let arguments = arguments.split(',').filter(|argument| !argument.is_empty()).map(str::to_string).collect();
    NamedType { names: vec![format!("app.{name}")], arguments }
}

fn component(name: &str, type_: &str, needs: Vec<ComponentNeed>) -> Component {
    Component { name: name.to_string(), type_: named(type_), needs, ..Default::default() }
}

fn need(type_: &str) -> ComponentNeed {
    ComponentNeed { type_: named(type_), label: "it".to_string(), ..Default::default() }
}

fn declared(name: &str, parents: &[&str]) -> DeclaredType {
    DeclaredType {
        qualified_name: format!("app.{name}"),
        parents: parents.iter().map(|parent| named(parent)).collect(),
        is_marker: false,
    }
}

fn map(components: Vec<Component>, types: Vec<DeclaredType>) -> ComponentMap {
    ComponentMap::new(vec![(PathBuf::from("a"), FileComponents { components, types })])
}

#[test]
fn a_need_is_given_what_implements_it_however_far_down() {
    let map = map(
        vec![component("a", "A", vec![need("Port"), need("Elsewhere")]), component("b", "B", vec![])],
        vec![declared("B", &["Base"]), declared("Base", &["Port"]), declared("Port", &["Base"])],
    );

    assert_eq!(map.given[0], [vec![1], vec![]], "and nothing of a library's");
    assert_eq!(map.users_of(1), [0]);
}

#[test]
fn of_several_the_name_the_preferred_one_and_the_label_decide() {
    let port = |name: &str| component(name, "Port", vec![]);
    let given = |need: ComponentNeed, preferred: bool| {
        let first = Component { is_preferred: preferred, ..port("first") };
        map(vec![component("a", "A", vec![need]), first, port("second")], vec![]).given[0][0].clone()
    };

    assert_eq!(given(need("Port"), false), [1, 2], "nothing says which");
    assert_eq!(given(need("Port"), true), [1]);
    assert_eq!(given(ComponentNeed { label: "second".to_string(), ..need("Port") }, false), [2]);
    assert_eq!(given(ComponentNeed { asked_name: Some("second".to_string()), ..need("Port") }, true), [2]);
    assert_eq!(given(ComponentNeed { takes_all: true, ..need("Port") }, true), [1, 2]);
}

#[test]
fn type_arguments_tell_two_of_one_type_apart() {
    let map = map(
        vec![
            component("a", "A", vec![need("Handler<Order>"), need("Handler")]),
            component("orders", "Orders", vec![]),
            component("users", "Users", vec![]),
            component("any", "Any", vec![]),
        ],
        vec![
            declared("Orders", &["Handler<Order>"]),
            declared("Users", &["Handler<User>"]),
            declared("Any", &["Handler<T>"]),
        ],
    );

    assert_eq!(map.given[0], [vec![1, 3], vec![1, 2, 3]]);
}

#[test]
fn a_component_marked_by_a_type_counts_only_if_that_is_a_marker() {
    let marked = |name: &str, by: &str| Component { marked_by: vec![named(by)], ..component(name, name, vec![]) };
    let map = map(
        vec![marked("A", "UseCase"), marked("B", "Sub"), marked("C", "Plain"), marked("D", "Unknown")],
        vec![
            DeclaredType { is_marker: true, ..declared("UseCase", &[]) },
            declared("Sub", &["UseCase"]),
            declared("Plain", &[]),
        ],
    );

    let names: Vec<&str> = map.components.iter().map(|(_, component)| component.name.as_str()).collect();
    assert_eq!(names, ["A", "B"]);
}

#[test]
fn a_library_type_is_met_by_any_name_it_may_have() {
    let library = |names: &[&str]| NamedType { names: names.iter().map(|name| name.to_string()).collect(), arguments: Vec::new() };
    let given = Component { type_: library(&["lib.Client"]), ..component("client", "x", vec![]) };
    let wants = ComponentNeed { type_: library(&["app.Client", "lib.Client"]), ..need("x") };
    let map = map(vec![component("a", "A", vec![wants]), given], vec![]);

    assert_eq!(map.given[0], [vec![1]]);
}
