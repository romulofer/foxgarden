use std::path::PathBuf;

use fg_extension::{Component, ComponentNeed, FileComponents, NamedType};

use super::*;

fn named(name: &str) -> NamedType {
    NamedType { names: vec![name.to_string()], arguments: Vec::new() }
}

/// A component for each line, which is its type and those it needs.
fn map(lines: &[&str]) -> ComponentMap {
    let component = |line: &&str| {
        let mut words = line.split(' ');
        let name = words.next().unwrap();
        let need = |type_: &str| ComponentNeed { type_: named(type_), label: type_.to_string(), ..Default::default() };
        Component { name: name.to_string(), type_: named(name), needs: words.map(need).collect(), ..Default::default() }
    };
    let components = lines.iter().map(component).collect();
    ComponentMap::new(vec![(PathBuf::from("a"), FileComponents { components, types: Vec::new() })])
}

/// `column:name` of each node.
fn placed(map: &ComponentMap, shown: &Neighborhood) -> Vec<String> {
    let name = |what: &What| match what {
        What::Component(index) => map.components[*index].1.name.clone(),
        What::Elsewhere(name) => format!("({name})"),
        What::More(count) => format!("+{count}"),
    };
    shown.nodes.iter().map(|node| format!("{}:{}", node.column, name(&node.what))).collect()
}

#[test]
fn users_stand_to_the_left_and_what_is_given_to_the_right_two_steps_far() {
    let map = map(&["far web", "web service", "service store Clock", "store disk", "disk end", "end", "other"]);
    let shown = Neighborhood::new(&map, 2);

    assert_eq!(placed(&map, &shown), ["0:service", "1:store", "1:(Clock)", "2:disk", "-1:web", "-2:far"]);
    // service to store and Clock, store to disk, web to service, far to web.
    assert_eq!(shown.edges, [(0, 1, false), (0, 2, false), (1, 3, false), (4, 0, false), (5, 4, false)]);
}

#[test]
fn a_circle_is_drawn_once() {
    let map = map(&["a b", "b a"]);
    let shown = Neighborhood::new(&map, 0);

    assert_eq!(placed(&map, &shown), ["0:a", "1:b"]);
    assert_eq!(shown.edges, [(0, 1, false), (1, 0, false)]);
}

#[test]
fn a_crowded_column_says_how_many_it_leaves_out() {
    let users: Vec<String> = (0..50).map(|number| format!("user{number} logger")).collect();
    let mut lines = vec!["logger"];
    lines.extend(users.iter().map(String::as_str));
    let map = map(&lines);
    let shown = Neighborhood::new(&map, 0);

    assert_eq!(shown.nodes.len(), 1 + MOST_IN_COLUMN + 1);
    assert_eq!(placed(&map, &shown).last().unwrap(), "-1:+10");
}

#[test]
fn no_two_nodes_lie_over_each_other() {
    let map = map(&["web service", "service store clock", "store", "clock", "job service"]);
    let rects = Neighborhood::new(&map, 1).rects(Pos2::new(500.0, 300.0));

    for (index, rect) in rects.iter().enumerate() {
        assert!(rects[index + 1..].iter().all(|other| !rect.intersects(*other)), "{rects:?}");
    }
    assert_eq!(rects[0].center(), Pos2::new(500.0, 300.0));
}
