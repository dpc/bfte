// SPDX-License-Identifier: MIT

use snafu::{ResultExt as _, Snafu};

pub mod fmt;

pub type BoxedError = Box<dyn std::error::Error + Send + Sync + 'static>;
pub type BoxedErrorResult<T> = std::result::Result<T, BoxedError>;
pub type WhateverResult<T> = std::result::Result<T, Whatever>;

/// Snafu's `Whatever`, but `Send + Sync`
#[derive(Debug, Snafu)]
#[snafu(whatever, display("{message}"))]
pub struct Whatever {
    #[snafu(source(from(Box<dyn std::error::Error + Send + Sync + 'static>, Some)))]
    source: Option<Box<dyn std::error::Error + Send + Sync + 'static>>,

    message: String,
}

impl Whatever {
    pub fn without_source(msg: &'static str) -> Self {
        Whatever {
            source: None,
            message: msg.to_string(),
        }
    }
}

#[macro_export]
macro_rules! whatever2 {
    ($msg: expr) => {
        Err($crate::Whatever::without_source($msg))
    };
}

pub trait ResultExt<T, E> {
    fn whatever_boxed_context(self, context: &str) -> BoxedErrorResult<T>;
}

impl<T, E> ResultExt<T, E> for Result<T, E>
where
    E: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    fn whatever_boxed_context(self, context: &str) -> BoxedErrorResult<T> {
        self.whatever_context::<_, Whatever>(context).boxed()
    }
}
