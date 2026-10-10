use super::{labeled_input, labeled_textarea};

#[test]
fn input_default_id_matches_label_and_preserves_name() {
    let rendered = labeled_input()
        .name("password")
        .label("Password")
        .r#type("password")
        .call()
        .into_string();

    assert_eq!(
        rendered,
        r#"<label for="password">Password</label><input type="password" id="password" name="password">"#
    );
}

#[test]
fn input_explicit_id_matches_label_and_preserves_name() {
    let rendered = labeled_input()
        .name("password")
        .label("Password")
        .id("login-password")
        .r#type("password")
        .call()
        .into_string();

    assert_eq!(
        rendered,
        r#"<label for="login-password">Password</label><input type="password" id="login-password" name="password">"#
    );
}

#[test]
fn textarea_default_id_matches_label_and_preserves_name() {
    let rendered = labeled_textarea()
        .name("invite")
        .label("Invite")
        .call()
        .into_string();

    assert_eq!(
        rendered,
        r#"<label for="invite">Invite</label><textarea id="invite" name="invite"></textarea>"#
    );
}

#[test]
fn textarea_explicit_id_matches_label_and_preserves_name() {
    let rendered = labeled_textarea()
        .name("invite")
        .label("Invite")
        .id("join-invite")
        .call()
        .into_string();

    assert_eq!(
        rendered,
        r#"<label for="join-invite">Invite</label><textarea id="join-invite" name="invite"></textarea>"#
    );
}
