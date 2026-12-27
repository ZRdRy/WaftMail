//! The parameters of a call and the shape of its answer.

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};
use waftmail_core::assistant::AiFailure;

/// What went wrong, as it crosses: a JSON string holding the message, or an AI failure's object.
#[derive(Debug)]
pub struct Failure(pub Value);

pub type Answer = Result<Value, Failure>;

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self(Value::String(message))
    }
}

impl From<&str> for Failure {
    fn from(message: &str) -> Self {
        Self::from(message.to_owned())
    }
}

impl From<waftmail_core::Error> for Failure {
    fn from(error: waftmail_core::Error) -> Self {
        Self::from(error.to_string())
    }
}

impl From<serde_json::Error> for Failure {
    fn from(error: serde_json::Error) -> Self {
        Self::from(error.to_string())
    }
}

impl From<AiFailure> for Failure {
    fn from(failure: AiFailure) -> Self {
        serde_json::to_value(&failure).map_or_else(Self::from, Self)
    }
}

/// An answer as JSON; `()` is `null`.
pub fn json<T: Serialize>(value: T) -> Answer {
    Ok(serde_json::to_value(value)?)
}

/// A call's parameters: a JSON object whose keys are the Rust parameter names in camelCase.
/// `null` means the same as leaving a key out.
#[derive(Debug, Default)]
pub struct Params(Map<String, Value>);

impl Params {
    pub fn parse(bytes: &[u8]) -> Result<Self, Failure> {
        if bytes.is_empty() {
            return Ok(Self::default());
        }
        let parsed: Option<Map<String, Value>> =
            serde_json::from_slice(bytes).map_err(|e| format!("parameters are not a JSON object: {e}"))?;
        Ok(Self(parsed.unwrap_or_default()))
    }

    pub fn optional<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, Failure> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => T::deserialize(value).map(Some).map_err(|e| format!("parameter {key}: {e}").into()),
        }
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Result<T, Failure> {
        self.optional(key)?.ok_or_else(|| format!("missing parameter: {key}").into())
    }

    pub fn text(&self, key: &str) -> Result<String, Failure> {
        self.get(key)
    }

    /// A string that may be left out.
    pub fn maybe(&self, key: &str) -> Result<Option<String>, Failure> {
        self.optional(key)
    }

    /// A boolean that is false when left out.
    pub fn flag(&self, key: &str) -> Result<bool, Failure> {
        Ok(self.optional(key)?.unwrap_or(false))
    }

    /// A request object, with `defaults` for the keys it leaves out.
    pub fn with_defaults<T: DeserializeOwned>(&self, key: &str, defaults: Value) -> Result<T, Failure> {
        let given: Map<String, Value> = self.get(key)?;
        let Value::Object(mut whole) = defaults else { return Err("defaults are an object".into()) };
        whole.extend(given.into_iter().filter(|(_, value)| !value.is_null()));
        serde_json::from_value(Value::Object(whole)).map_err(|e| format!("parameter {key}: {e}").into())
    }
}
