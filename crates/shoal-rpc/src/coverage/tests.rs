use std::collections::HashSet;

use super::*;
use crate::declaration::{Declaration, Visit};

#[derive(Default)]
struct Declared(HashSet<&'static str>);

impl Visit for Declared {
    fn declared<M: Declaration>(&mut self) {
        self.0.insert(M::NAME);
    }
}

#[test]
fn every_exposed_request_names_declared_methods() {
    let mut declared = Declared::default();
    crate::methods::each(&mut declared);

    let undeclared: Vec<(&str, &str)> = requests()
        .flat_map(|request| match request.coverage {
            Exposed(methods) => methods
                .iter()
                .map(|method| (request.name, *method))
                .collect(),
            Planned | Excluded(_) => Vec::new(),
        })
        .filter(|(_, method)| !declared.0.contains(method))
        .collect();

    assert_eq!(undeclared, []);
}
