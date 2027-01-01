//! What went wrong with a model request, in words a reader understands, and what they can
//! do about it. The provider's own text stays in `detail` for anyone troubleshooting.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiFailureKind {
    /// No service, address or model set up yet; or the address is wrong.
    Setup,
    /// The service does not accept the key.
    Key,
    /// The account has run out of credit.
    Quota,
    /// Too many requests for now.
    RateLimited,
    /// The service does not have the model asked for.
    Model,
    /// The service is not offered where the reader is.
    Region,
    /// More text than the model takes at once.
    TooLong,
    /// The service declined the content.
    Refused,
    Timeout,
    Network,
    /// The service failed on its side.
    Server,
    /// Any other refusal of the request.
    Rejected,
    /// The answer was empty or not in the expected form.
    Output,
    /// The reader stopped it.
    Cancelled,
    /// Waft could not prepare the request, such as a mail that is no longer there.
    App,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AiFailure {
    pub kind: AiFailureKind,
    /// Chinese source text; the interface shows it in the reader's language.
    pub message: String,
    pub detail: String,
}

impl AiFailure {
    pub fn new(kind: AiFailureKind, message: impl Into<String>) -> Self {
        Self { kind, message: message.into(), detail: String::new() }
    }

    fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn not_set_up() -> Self {
        Self::new(AiFailureKind::Setup, "还没有设置 AI 服务")
    }

    /// An error of Waft's own, worded as it already is.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(AiFailureKind::App, message)
    }

    pub fn cancelled() -> Self {
        Self::new(AiFailureKind::Cancelled, "已停止")
    }

    pub fn timeout() -> Self {
        Self::new(AiFailureKind::Timeout, "AI 服务太久没有回应，请稍后重试")
    }

    pub fn empty() -> Self {
        Self::new(AiFailureKind::Output, "AI 没有返回内容，请重试")
    }

    pub fn malformed(detail: impl Into<String>) -> Self {
        Self::new(AiFailureKind::Output, "AI 返回的内容不完整，请重试").with_detail(detail)
    }

    pub fn transport(error: &reqwest::Error) -> Self {
        if error.is_timeout() {
            return Self::timeout().with_detail(error.to_string());
        }
        Self::new(AiFailureKind::Network, "连不上 AI 服务，请检查网络或服务地址").with_detail(error.to_string())
    }

    /// An error the service reported in the middle of a streamed answer.
    pub fn in_stream(body: &str, model: &str) -> Self {
        let failure = classify(0, body, model);
        if failure.kind == AiFailureKind::Rejected {
            return Self::new(AiFailureKind::Server, "AI 服务中途出错，请重试").with_detail(failure.detail);
        }
        failure
    }
}

impl From<AiFailure> for String {
    fn from(failure: AiFailure) -> Self {
        failure.message
    }
}

/// The provider's own words: its `error.message` when the body is the usual JSON.
fn provider_text(body: &str) -> String {
    let parsed = serde_json::from_str::<serde_json::Value>(body).ok();
    let message = parsed.as_ref().and_then(|value| {
        let error = value.get("error").unwrap_or(value);
        error
            .get("message")
            .or_else(|| error.get("msg"))
            .and_then(|m| m.as_str())
            .or_else(|| error.as_str())
            .map(str::to_owned)
    });
    let text = message.unwrap_or_else(|| body.trim().to_owned());
    text.chars().take(300).collect()
}

fn mentions(text: &str, words: &[&str]) -> bool {
    words.iter().any(|word| text.contains(word))
}

/// Sorts a refused request (`status` 0 for an error inside a stream) by what the reader can do.
pub fn classify(status: u16, body: &str, model: &str) -> AiFailure {
    use AiFailureKind::*;
    let detail = provider_text(body);
    let text = body.to_lowercase();
    let failure = |kind, message: String| AiFailure::new(kind, message).with_detail(detail.clone());

    if mentions(&text, &["unsupported_country", "location is not supported", "region is not supported", "territory not supported", "not available in your region", "unsupported region"]) {
        return failure(Region, "这个 AI 服务不对你所在的地区开放，请换一个服务".into());
    }
    if status == 402
        || mentions(&text, &["insufficient_quota", "insufficient balance", "insufficient_balance", "credit balance", "exceeded your current quota", "billing", "余额不足", "欠费", "arrears", "out of credits", "payment required"])
    {
        return failure(Quota, "AI 服务的额度或余额用完了，充值后再试".into());
    }
    if status == 401
        || mentions(&text, &["invalid_api_key", "invalid api key", "incorrect api key", "api key not valid", "invalid x-api-key", "api key is invalid", "authentication_error", "unauthorized", "invalid token", "无效的令牌", "api key 无效", "鉴权失败"])
    {
        return failure(Key, "AI 服务不认这个密钥，可能填错了或已失效".into());
    }
    // A model can exist and reject an option ("reasoning_effort is not supported with
    // this model"). Let the chat request handle that refusal before suggesting a new model.
    let option_error = mentions(&text, &["thinking", "reasoning", "response_format", "json_object", "unsupported_parameter"]);
    let model_missing = mentions(&text, &["model_not_found", "model not exist", "model does not exist", "unknown model", "invalid model", "not a valid model", "no such model", "模型不存在"])
        || (!option_error && text.contains("model")
            && mentions(&text, &["does not exist", "not found", "not exist", "is not supported", "not supported", "unavailable", "deprecated", "retired", "decommissioned"]));
    if model_missing {
        return failure(Model, format!("AI 服务找不到模型「{}」，请换一个模型", model.trim()));
    }
    if mentions(&text, &["context_length", "context length", "maximum context", "prompt is too long", "too many tokens", "input is too long", "tokens exceed", "too long"]) {
        return failure(TooLong, "内容太长，超出了模型一次能处理的长度".into());
    }
    if mentions(&text, &["content_filter", "content management policy", "content exists risk", "safety", "inappropriate", "sensitive", "敏感", "违规"]) {
        return failure(Refused, "AI 服务拒绝处理这段内容".into());
    }
    match status {
        403 => failure(Key, "AI 服务拒绝了这个密钥的访问，请检查密钥的权限".into()),
        404 => failure(Setup, "服务地址不对，请检查 API 基础地址".into()),
        408 => AiFailure::timeout().with_detail(detail),
        429 => failure(RateLimited, "请求太频繁，被 AI 服务限流了，稍等一会儿再试".into()),
        500..=599 => failure(Server, format!("AI 服务暂时出错（{status}），请稍后重试")),
        0 => failure(Rejected, "AI 服务中途出错，请重试".into()),
        _ => failure(Rejected, format!("AI 服务拒绝了这次请求（{status}）")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use AiFailureKind::*;

    #[test]
    fn provider_errors_become_what_the_reader_can_do() {
        let cases = [
            (401, r#"{"error":{"message":"Incorrect API key provided: sk-abc","type":"invalid_request_error","code":"invalid_api_key"}}"#, Key),
            (400, r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#, Key),
            (402, r#"{"error":{"message":"Insufficient Balance","type":"unknown_error"}}"#, Quota),
            (429, r#"{"error":{"message":"You exceeded your current quota, please check your plan and billing details.","code":"insufficient_quota"}}"#, Quota),
            (400, r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low to access the Anthropic API."}}"#, Quota),
            (429, r#"{"error":{"message":"Rate limit reached for requests","type":"requests"}}"#, RateLimited),
            (400, r#"{"error":{"message":"Model Not Exist","type":"invalid_request_error"}}"#, Model),
            (404, r#"{"error":{"message":"The model `gpt-4o-mini` does not exist or you do not have access to it.","code":"model_not_found"}}"#, Model),
            (404, r#"{"error":"model \"qwen2.5:14b\" not found, try pulling it first"}"#, Model),
            (403, r#"{"error":{"code":"unsupported_country_region_territory","message":"Country, region, or territory not supported"}}"#, Region),
            (400, r#"{"error":{"code":400,"message":"User location is not supported for the API use.","status":"FAILED_PRECONDITION"}}"#, Region),
            (400, r#"{"error":{"message":"This model's maximum context length is 128000 tokens.","code":"context_length_exceeded"}}"#, TooLong),
            (400, r#"{"error":{"message":"Content Exists Risk"}}"#, Refused),
            (404, "<html>Not Found</html>", Setup),
            (503, r#"{"error":{"message":"The server is overloaded"}}"#, Server),
            (529, r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#, Server),
            (418, "teapot", Rejected),
        ];
        for (status, body, kind) in cases {
            let failure = classify(status, body, "sample-model");
            assert_eq!(failure.kind, kind, "{status} {body}");
            assert!(!failure.message.is_empty() && !failure.message.contains("error"), "{}", failure.message);
        }
    }

    #[test]
    fn the_message_names_the_missing_model_and_keeps_the_providers_words_as_detail() {
        let failure = classify(400, r#"{"error":{"message":"Model Not Exist","type":"invalid_request_error"}}"#, " deepseek-chat ");
        assert_eq!(failure.message, "AI 服务找不到模型「deepseek-chat」，请换一个模型");
        assert_eq!(failure.detail, "Model Not Exist");
        assert_eq!(classify(500, "", "m").message, "AI 服务暂时出错（500），请稍后重试");
        let long = "x".repeat(900);
        assert_eq!(classify(418, &long, "m").detail.len(), 300);
    }

    #[test]
    fn an_error_inside_a_stream_is_never_left_unexplained() {
        assert_eq!(AiFailure::in_stream(r#"{"error":{"message":"Insufficient Balance"}}"#, "m").kind, Quota);
        let odd = AiFailure::in_stream(r#"{"error":{"message":"something broke"}}"#, "m");
        assert_eq!((odd.kind, odd.message.as_str(), odd.detail.as_str()), (Server, "AI 服务中途出错，请重试", "something broke"));
    }
}
