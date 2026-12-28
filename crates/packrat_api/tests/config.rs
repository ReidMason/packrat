use std::time::Duration;

use packrat_api::{ModelVars, parse_flag, parse_model, parse_origins};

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

#[test]
fn a_model_is_set_up_from_a_url_and_a_name() {
    let settings = parse_model(ModelVars {
        url: Some(" http://localhost:11434/v1 ".into()),
        name: Some("some-model".into()),
        ..ModelVars::default()
    })
    .unwrap()
    .unwrap();

    assert_eq!(settings.base_url, "http://localhost:11434/v1");
    assert_eq!(settings.model, "some-model");
    assert_eq!(settings.api_key, None);
    assert_eq!(settings.timeout, Duration::from_secs(120));

    let settings = parse_model(ModelVars {
        url: Some("http://localhost:11434/v1".into()),
        name: Some("some-model".into()),
        api_key: Some("sk-secret".into()),
        timeout_seconds: Some("30".into()),
    })
    .unwrap()
    .unwrap();

    assert_eq!(settings.api_key.as_deref(), Some("sk-secret"));
    assert_eq!(settings.timeout, Duration::from_secs(30));
}

#[test]
fn there_is_no_model_by_default() {
    let blank = || Some(" ".to_string());

    assert!(parse_model(ModelVars::default()).unwrap().is_none());
    assert!(
        parse_model(ModelVars {
            url: blank(),
            name: blank(),
            api_key: blank(),
            timeout_seconds: blank(),
        })
        .unwrap()
        .is_none()
    );
}

#[test]
fn an_incomplete_model_setup_is_rejected() {
    let vars = |url: &str, name: &str, timeout: &str| ModelVars {
        url: Some(url.into()),
        name: Some(name.into()),
        api_key: Some("sk-secret".into()),
        timeout_seconds: Some(timeout.into()),
    };
    for vars in [
        vars("http://localhost/v1", "", ""),
        vars("", "some-model", ""),
        vars("http://localhost/v1", "some-model", "0"),
        vars("http://localhost/v1", "some-model", "soon"),
    ] {
        let error = parse_model(vars).err().unwrap();
        assert!(error.starts_with("PACKRAT_MODEL_"), "{error}");
        assert!(!error.contains("sk-secret"), "{error}");
    }
}
