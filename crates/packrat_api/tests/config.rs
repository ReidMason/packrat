use packrat_api::{parse_flag, parse_origins};

#[test]
fn flags_use_the_default_until_set() {
    for unset in [None, Some(""), Some("  ")] {
        assert_eq!(parse_flag("FLAG", unset, true), Ok(true));
        assert_eq!(parse_flag("FLAG", unset, false), Ok(false));
    }
    assert_eq!(parse_flag("FLAG", Some("false"), true), Ok(false));
    assert_eq!(parse_flag("FLAG", Some(" true "), false), Ok(true));
    assert!(parse_flag("FLAG", Some("nope"), true).is_err());
}

#[test]
fn origins_are_a_comma_separated_list() {
    assert_eq!(parse_origins("ORIGINS", None), Ok(vec![]));
    assert_eq!(
        parse_origins("ORIGINS", Some("https://a.example, http://localhost:8080,")).unwrap(),
        ["https://a.example", "http://localhost:8080"]
    );
}

#[test]
fn origins_that_browsers_never_send_are_rejected() {
    for origin in ["*", "a.example", "https://a.example/", "https://"] {
        assert!(parse_origins("ORIGINS", Some(origin)).is_err(), "{origin}");
    }
}
