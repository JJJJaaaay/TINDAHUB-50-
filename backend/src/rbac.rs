pub const RESOURCES: &[&str] = &[
    "products", "suppliers", "inventory", "orders", "shipments", "payments", "refunds", "purchasing", "pos", "warehouse",
    "customers", "crm", "promotions", "accounting", "reports", "settings", "staff", "audit",
];
pub const ACTIONS: &[&str] = &["view", "create", "edit", "delete", "approve", "process"];

pub fn catalog() -> Vec<String> {
    RESOURCES.iter().flat_map(|r| ACTIONS.iter().map(move |a| format!("{r}.{a}"))).collect()
}

pub fn is_valid(code: &str) -> bool {
    match code.split_once('.') {
        Some((r, a)) => RESOURCES.contains(&r) && ACTIONS.contains(&a),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_and_validation() {
        assert_eq!(catalog().len(), RESOURCES.len() * ACTIONS.len());
        assert!(is_valid("orders.process"));
        assert!(!is_valid("orders.fly"));
        assert!(!is_valid("nonsense.view"));
        assert!(!is_valid("orders"));
    }
}
