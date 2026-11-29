//! What an agy chat says of itself: how full its context is, what its
//! steps cost, from the tokens on its `PLANNER_RESPONSE` steps.

use crate::{
    agents::integrations::common::files::{json_lines, lines_back},
    ai_work::{
        context::{Context, num},
        usage::{Message, Usage, iso_ms},
    },
};

/// The context of the agy chat whose transcript ends with `tail`: each
/// model step says what its request sent; agy names no window.
pub(crate) fn context(tail: &[u8]) -> Option<Context> {
    lines_back(tail).find_map(|v| {
        if v["type"] != "PLANNER_RESPONSE" {
            return None;
        }
        let used = num(&v["input_tokens"]) + num(&v["cache_read_tokens"]);
        (used > 0).then_some(Context { used, window: None })
    })
}

/// agy's transcript: each model step says what its request used, its cached
/// input apart.
pub(crate) fn usage(raw: &[u8]) -> Vec<Message> {
    (json_lines(raw))
        .filter_map(|(_, v)| {
            if v["type"] != "PLANNER_RESPONSE" || v.get("input_tokens").is_none() {
                return None;
            }
            Some(Message {
                at_ms: v["created_at"].as_str().and_then(iso_ms).unwrap_or(0),
                model: v["model"].as_str().unwrap_or_default().to_owned(),
                sidechain: false,
                usage: Usage {
                    messages: 1,
                    tool_calls: v["tool_calls"].as_array().map_or(0, |c| c.len() as u64),
                    input: num(&v["input_tokens"]),
                    output: num(&v["output_tokens"]),
                    cache_create: 0,
                    cache_read: num(&v["cache_read_tokens"]),
                },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_work::{AgentKind, usage::read};

    const RAW: &str = concat!(
        r#"{"step_index":0,"source":"USER_EXPLICIT","type":"USER_INPUT","content":"hi"}"#,
        "\n",
        r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-11-24T19:48:00Z","model":"m1","input_tokens":9396,"cache_read_tokens":0,"output_tokens":287,"tool_calls":[{"name":"read_file"},{"name":"run_command"}]}"#,
        "\n",
        r#"{"step_index":3,"source":"SYSTEM","type":"RUN_COMMAND","content":"ok"}"#,
        "\n",
        r#"{"step_index":5,"source":"MODEL","type":"PLANNER_RESPONSE","created_at":"2026-11-24T19:48:15Z","model":"m1","input_tokens":2245,"cache_read_tokens":9397,"output_tokens":134}"#,
        "\n",
    );

    #[test]
    fn agy_context_is_its_last_steps_input() {
        let got = context(RAW.as_bytes()).unwrap();
        assert_eq!((got.used, got.window), (2245 + 9397, None));
    }

    #[test]
    fn agy_steps_say_their_own_usage() {
        let got = read(AgentKind::Antigravity, RAW.as_bytes());
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].at_ms, iso_ms("2026-11-24T19:48:00Z").unwrap());
        let u = &got[0].usage;
        assert_eq!(
            (u.tool_calls, u.input, u.output, u.cache_read),
            (2, 9396, 287, 0)
        );
        assert_eq!(got[1].usage.cache_read, 9397);
    }
}
