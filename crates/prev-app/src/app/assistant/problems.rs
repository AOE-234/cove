use super::{Problem, Provider, provider_label};

pub(in crate::app) fn problem_text(problem: &Problem, provider: Provider, model: &str) -> String {
    let provider = provider_label(provider);
    match problem {
        Problem::ContextTooSmall => prev::fl!("assistant-problem-context", model = model),
        Problem::Key => prev::fl!("assistant-problem-key", provider = provider),
        Problem::RateLimited(said) if said.trim().is_empty() || said.trim() == "{}" => {
            prev::fl!("assistant-problem-rate", provider = provider)
        }
        Problem::RateLimited(said) => prev::fl!(
            "assistant-problem-rate-said",
            provider = provider,
            message = said.as_str()
        ),
        Problem::NoCredit => prev::fl!("assistant-problem-credit", provider = provider),
        Problem::NoSuchModel => prev::fl!(
            "assistant-problem-model",
            provider = provider,
            model = model
        ),
        Problem::Unavailable => prev::fl!("assistant-problem-unavailable", provider = provider),
        Problem::Unreachable => prev::fl!("assistant-problem-unreachable", provider = provider),
        Problem::Refused => prev::fl!("assistant-problem-refused", model = model),
        Problem::Other(message) => prev::fl!(
            "assistant-problem-other",
            model = model,
            message = message.as_str()
        ),
    }
}
