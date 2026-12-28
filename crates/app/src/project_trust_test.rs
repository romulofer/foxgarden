use std::collections::HashMap;

use super::*;

#[derive(Default)]
struct Stored(HashMap<String, String>);

impl eframe::Storage for Stored {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

#[test]
fn projects_known_from_before_are_trusted_and_new_ones_asked_for() {
    let (old, new) = (PathBuf::from("/old"), PathBuf::from("/new"));
    let mut storage = Stored::default();
    let mut trust = ProjectTrust::restore(&storage, std::slice::from_ref(&old));
    trust.ask_for_all();
    assert!(trust.is_trusted(None) && trust.is_trusted(Some(&old)));
    assert!(!trust.is_trusted(Some(&new)));
    trust.persist(&mut storage);

    // It was opened since, but not trusted.
    let mut trust = ProjectTrust::restore(&storage, &[old.clone(), new.clone()]);
    trust.ask_for_all();
    assert!(trust.is_trusted(Some(&old)) && !trust.is_trusted(Some(&new)));
    trust.trust(&new);
    trust.persist(&mut storage);
    let mut trust = ProjectTrust::restore(&storage, &[]);
    trust.ask_for_all();
    assert!(trust.is_trusted(Some(&new)));
}
