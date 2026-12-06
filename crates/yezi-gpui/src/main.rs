fn main() {
    let _ = yezi_core::window_size::DEFAULT_WIDTH;
    println!("YeZi v{}", env!("CARGO_PKG_VERSION"));
}

#[cfg(test)]
mod tests {
    #[test]
    fn placeholder_version_is_non_empty() {
        assert!(!env!("CARGO_PKG_VERSION").is_empty());
    }
}
