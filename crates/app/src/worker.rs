use std::panic::AssertUnwindSafe;

pub fn catch<T>(what: &str, f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|p| {
        let msg = p
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| p.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unknown panic".into());
        Err(format!("{what} crashed: {msg}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passes_results_through() {
        assert_eq!(catch("x", || Ok(5)), Ok(5));
        assert_eq!(catch::<()>("x", || Err("bad".into())), Err("bad".to_string()));
    }

    #[test]
    fn panics_become_messages() {
        let err = catch::<()>("file reader", || panic!("boom")).unwrap_err();
        assert_eq!(err, "file reader crashed: boom");
        let err = catch::<()>("loader", || panic!("{}", String::from("owned"))).unwrap_err();
        assert_eq!(err, "loader crashed: owned");
    }
}
