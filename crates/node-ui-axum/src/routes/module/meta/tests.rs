use axum::Form;
use axum::body::Body;
use axum::extract::FromRequest as _;
use axum::extract::rejection::FormRejection;
use axum::http::Request;
use bfte_consensus_core::module::ModuleId;

use super::{
    MetaValue, MetaVoteForm, VoteRetry, display_meta_value, render_approval_value, render_vote_form,
};

#[test]
fn pending_values_show_size_and_replacement_without_rendering_payload() {
    let pending = std::collections::BTreeMap::from([
        (7, std::sync::Arc::<[u8]>::from(vec![b'Z'; 1_000_001])),
        (8, std::sync::Arc::<[u8]>::from(b"secret".as_slice())),
    ]);
    let html =
        super::render_pending_values(bfte_consensus_core::module::ModuleId::new(42), &pending)
            .into_string();
    assert!(html.contains("/ui/module/42/meta_key/7"));
    assert!(html.contains("1000001 bytes"));
    assert_eq!(html.matches("(oversized;").count(), 1);
    assert!(html.contains("6 bytes"));
    assert!(!html.contains("ZZZ"));
    assert!(!html.contains("secret"));
    assert!(html.len() < 1000);
    assert!(
        super::render_pending_values(
            bfte_consensus_core::module::ModuleId::new(42),
            &Default::default()
        )
        .into_string()
        .contains("No local pending values.")
    );
}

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
async fn rejected_vote_form_preserves_bytes_and_explains_retry() {
    let value = std::sync::Arc::<[u8]>::from(vec![b'X'; 1_000_000]);
    let error = bfte_module_meta::MetaModule::check_proposed_value(7, &value)
        .unwrap_err()
        .to_string();
    let html = render_vote_form(
        ModuleId::new(42),
        7,
        Some(VoteRetry::Oversized {
            value: &value,
            error,
        }),
    )
    .into_string();
    assert!(html.contains("role=\"alert\""));
    assert!(html.contains("limit is 983288"));
    assert!(html.contains("previous pending value has not changed"));
    assert!(html.contains("action=\"/ui/module/42/meta_key/7/vote\""));
    assert!(html.contains("type=\"submit\""));
    let value_field = html
        .split("id=\"value\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    let Form(retry) = parse_vote(value_field).await.unwrap();
    assert_eq!(retry.value, MetaValue::Bytes(value));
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
        assert_eq!(form.value, MetaValue::Bytes((*value).into()));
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
        assert_eq!(form.value, MetaValue::Bytes((*expected).into()));
    }
}

#[tokio::test]
async fn malformed_hex_stays_distinct_from_decoded_bytes() {
    for input in ["0x1", "0Xabc", "0xzz", "0X\"><&'"] {
        let Form(form) = parse_vote(input).await.expect("readable submitted form");
        assert_eq!(form.value, MetaValue::InvalidHex(input.to_owned()));
    }
}

#[tokio::test]
async fn displayed_values_are_distinct_and_can_be_voted_for() {
    let values: &[(&[u8], &str)] = &[
        (b"0xff", "0x30786666"),
        (b"\xff", "0xff"),
        (b"", "0x"),
        (b"0x", "0x3078"),
        (b"0X", "0x3058"),
        (b"0Xbad", "0x3058626164"),
        (b"ordinary text &<>", "ordinary text &<>"),
        (b" a", "0x2061"),
        (b"a ", "0x6120"),
        (b"a b", "a b"),
        (b"a  b", "0x61202062"),
        (b"a\tb", "0x610962"),
        (b"a\nb", "0x610a62"),
        (b"\0\x7f", "0x007f"),
        ("café".as_bytes(), "0x636166c3a9"),
    ];
    for (value, label) in values {
        let displayed = display_meta_value(value);
        assert_eq!(displayed, *label);
        let Form(form) = parse_vote(&displayed).await.expect("valid displayed vote");
        assert_eq!(form.value, MetaValue::Bytes((*value).into()));
    }
}
