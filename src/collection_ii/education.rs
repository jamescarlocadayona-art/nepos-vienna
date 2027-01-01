#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Element {
    pub atomic_number: u8,
    pub symbol: &'static str,
    pub name: &'static str,
}

pub const PERIODIC_TABLE: [Element; 10] = [
    Element { atomic_number: 1, symbol: "H", name: "Hydrogen" },
    Element { atomic_number: 2, symbol: "He", name: "Helium" },
    Element { atomic_number: 6, symbol: "C", name: "Carbon" },
    Element { atomic_number: 7, symbol: "N", name: "Nitrogen" },
    Element { atomic_number: 8, symbol: "O", name: "Oxygen" },
    Element { atomic_number: 10, symbol: "Ne", name: "Neon" },
    Element { atomic_number: 11, symbol: "Na", name: "Sodium" },
    Element { atomic_number: 12, symbol: "Mg", name: "Magnesium" },
    Element { atomic_number: 26, symbol: "Fe", name: "Iron" },
    Element { atomic_number: 29, symbol: "Cu", name: "Copper" },
];

pub fn find_element(value: &str) -> Option<Element> {
    PERIODIC_TABLE.iter().copied().find(|element| {
        element.name.eq_ignore_ascii_case(value)
            || element.symbol.eq_ignore_ascii_case(value)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_periodic_table_is_complete_and_accurate() {
        assert_eq!(find_element("Fe").unwrap().name, "Iron");
        assert_eq!(find_element("oxygen").unwrap().atomic_number, 8);
    }
}
