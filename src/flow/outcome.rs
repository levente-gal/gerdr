//! What came of a request asked of the flow daemon, read the same way by
//! every client: done with its answer, refused and why, or not done.

use super::{Held, Level, Reply, engine::Effect};
use serde_json::Value;

/// A request the flow daemon did: what it answers, what the flow says of
/// it, and the records it changed, as saved.
#[derive(Debug, Default)]
pub(crate) struct Done {
    pub value: Value,
    pub said: Vec<Effect>,
    pub changed: Vec<Held>,
}

/// What came of a request asked of the flow daemon.
#[derive(Debug)]
pub(crate) enum Outcome {
    Done(Done),
    /// The flow answered no, for this reason.
    Refused {
        why: String,
        level: Level,
    },
    /// It never got done: the daemon failing it, not answering, or
    /// answering what a request isn't answered.
    NotDone(String),
}

impl Outcome {
    /// What `reply` to a request comes to; `Err`: the daemon didn't answer.
    pub(crate) fn of(reply: Result<Reply, String>) -> Self {
        match reply {
            Ok(Reply::Done {
                value,
                said,
                changed,
            }) => Self::Done(Done {
                value,
                said,
                changed,
            }),
            Ok(Reply::Refused { why, level }) => Self::Refused { why, level },
            Ok(Reply::Error { why }) | Err(why) => Self::NotDone(why),
            Ok(other) => {
                tracing::warn!("flow: unexpected answer: {other:?}");
                Self::NotDone("The flow daemon answered something unexpected".into())
            }
        }
    }

    /// What was done, else why not.
    pub(crate) fn done(self) -> Result<Done, super::ask::Failed> {
        use super::ask::Failed;
        match self {
            Self::Done(done) => Ok(done),
            Self::Refused { why, level } => Err(Failed::Refused { why, level }),
            Self::NotDone(why) => Err(Failed::NotDone(why)),
        }
    }

    /// What it answers, else why not.
    pub(crate) fn value(self) -> Result<Value, String> {
        match self {
            Self::Done(done) => Ok(done.value),
            Self::Refused { why, .. } | Self::NotDone(why) => Err(why),
        }
    }
}

/// A command's answer, `value`, read as `T`: null is `T`'s default (what a
/// command answers that has nothing to say, or refused and said why); any
/// other value that isn't a `T` is an error, never a default.
pub(crate) fn read_answer<T: serde::de::DeserializeOwned + Default>(
    value: Value,
) -> Result<T, serde_json::Error> {
    if value.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(value)
}

impl Level {
    /// The word a browser shows it by.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Level::Success => "success",
            Level::Notice => "info",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_reply_comes_to_one_outcome() {
        let done = Outcome::of(Ok(Reply::Done {
            value: json!(true),
            said: Vec::new(),
            changed: Vec::new(),
        }));
        assert!(matches!(done, Outcome::Done(Done { ref value, .. }) if *value == json!(true)));
        let refused = Outcome::of(Ok(Reply::Refused {
            why: "no".into(),
            level: Level::Warning,
        }));
        assert!(
            matches!(refused, Outcome::Refused { ref why, level: Level::Warning } if why == "no")
        );
        let failed = Outcome::of(Ok(Reply::Error {
            why: "broke".into(),
        }));
        assert!(matches!(failed, Outcome::NotDone(ref why) if why == "broke"));
        let down = Outcome::of(Err("gone".into()));
        assert!(matches!(down, Outcome::NotDone(ref why) if why == "gone"));
        let odd = Outcome::of(Ok(Reply::Subscribed));
        assert!(matches!(odd, Outcome::NotDone(_)));
        assert_eq!(
            Outcome::of(Ok(Reply::Subscribed)).value().unwrap_err(),
            "The flow daemon answered something unexpected"
        );
    }

    #[test]
    fn an_answer_reads_as_its_type_or_not_at_all() {
        assert!(!read_answer::<bool>(Value::Null).unwrap());
        assert_eq!(read_answer::<Option<String>>(Value::Null).unwrap(), None);
        assert!(read_answer::<bool>(json!(true)).unwrap());
        assert_eq!(read_answer::<Option<usize>>(json!(3)).unwrap(), Some(3));
        assert!(read_answer::<bool>(json!("why not")).is_err());
        assert!(read_answer::<Option<usize>>(json!(true)).is_err());
        assert!(read_answer::<()>(json!(true)).is_err());
    }
}
