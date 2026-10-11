use axum::Form;
use axum::body::Body;
use axum::extract::FromRequest as _;
use axum::extract::rejection::FormRejection;
use axum::http::Request;

use super::{MetaVoteForm, render_approval_value};

async fn parse_vote(value: &str) -> Result<Form<MetaVoteForm>, FormRejection> {
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("value", value)
        .finish();
    let request = Request::builder()
        .method("POST")
        .uri("/ui/module/0/meta_key/0/vote")
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(body))
        .expect("valid form request");
    Form::<MetaVoteForm>::from_request(request, &()).await
}

#[tokio::test]
async fn rendered_approval_preserves_original_bytes() {
    let all_bytes: Vec<u8> = (0..=255).collect();
    let values: &[&[u8]] = &[
        b"",
        b"ordinary ASCII",
        "Zażółć gęślą jaźń 🦀".as_bytes(),
        b"0x41",
        b"0X41",
        b"0xhello",
        b"0x",
        b"0X",
        b"0x1",
        b"0Xabc",
        b"&\"'<>+%=",
        b"\0",
        b"\r",
        b"\n",
        b"\r\n",
        b"\x01\x1f\x7f",
        b"\xff\xfe\xc0\x80",
        &all_bytes,
    ];

    for value in values {
        let rendered = render_approval_value(value).into_string();
        let field = rendered
            .strip_prefix("<input type=\"hidden\" name=\"value\" value=\"")
            .and_then(|field| field.strip_suffix("\">"))
            .expect("production hidden value field");
        let hex_value = field.strip_prefix("0x").expect("unconditional hex prefix");
        assert!(hex_value.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_eq!(hex_value.len(), value.len() * 2);

        let Form(form) = parse_vote(field).await.expect("valid approval form");
        assert_eq!(form.value.0.as_ref(), *value, "input bytes: {value:?}");
    }
}

#[tokio::test]
async fn manual_vote_input_contract_is_unchanged() {
    let valid: &[(&str, &[u8])] = &[
        ("ordinary text", b"ordinary text"),
        ("🦀", "🦀".as_bytes()),
        ("&\"'<>+%=", b"&\"'<>+%="),
        ("0x41", b"A"),
        ("0X41", b"A"),
        ("0x", b""),
        ("0X", b""),
        ("0x30783431", b"0x41"),
    ];
    for (input, expected) in valid {
        let Form(form) = parse_vote(input).await.expect("valid manual vote");
        assert_eq!(form.value.0.as_ref(), *expected, "input: {input:?}");
    }
    for input in ["0xhello", "0Xhello", "0x1", "0Xabc"] {
        assert!(parse_vote(input).await.is_err(), "input: {input:?}");
    }
}
