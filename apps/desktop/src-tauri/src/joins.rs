use std::{
    collections::{BTreeSet, HashSet},
    time::Duration,
};

use relay_schema::{Identifier, utc_timestamp};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::UtcDateTime;
use uuid::Uuid;

use crate::{
    transport::{ConnectionError, RelayClient},
    views::PodId,
};

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JoinRole {
    Worker,
    SubpodOwner,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
pub enum JoinState {
    Pending {},
    Approved {
        actor: Identifier,
        #[serde(with = "utc_timestamp")]
        at: UtcDateTime,
        role: JoinRole,
    },
    Denied {
        actor: Identifier,
        #[serde(with = "utc_timestamp")]
        at: UtcDateTime,
        reason: Option<String>,
    },
    Withdrawn {
        actor: Identifier,
        #[serde(with = "utc_timestamp")]
        at: UtcDateTime,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JoinRequest {
    pub pod: PodId,
    pub id: Uuid,
    pub requester: Identifier,
    #[serde(with = "utc_timestamp")]
    pub created_at: UtcDateTime,
    pub state: JoinState,
}

#[derive(Deserialize)]
struct JoinPage {
    requests: Vec<JoinRequest>,
    next: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JoinWrite {
    pub pod: PodId,
    pub id: Uuid,
    pub action: JoinAction,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum JoinAction {
    Request {},
    Withdraw {},
    Approve { role: JoinRole },
    Deny { reason: Option<String> },
}

impl RelayClient {
    pub async fn list_join_requests(
        &self,
        actor: &Identifier,
        pod: Option<&PodId>,
    ) -> Result<Vec<JoinRequest>, ConnectionError> {
        tokio::time::timeout(Duration::from_secs(30), async {
            let mut args = json!({});
            if let Some(pod) = pod {
                args["pod"] = json!(pod);
            }
            let mut requests = Vec::new();
            let mut ids = BTreeSet::new();
            let mut cursors = HashSet::new();
            loop {
                let page: JoinPage = self.call_tool("pod_join_list", args.clone()).await?;
                for request in page.requests {
                    if request.id.is_nil()
                        || pod.map_or(&request.requester != actor, |pod| &request.pod != pod)
                    {
                        return Err(ConnectionError::Protocol);
                    }
                    if ids.insert((request.pod.clone(), request.id)) {
                        requests.push(request);
                    }
                }
                match page.next {
                    Some(cursor) if cursors.insert(cursor.clone()) => {
                        args["cursor"] = json!(cursor)
                    }
                    Some(_) => return Err(ConnectionError::Protocol),
                    None => return Ok(requests),
                }
            }
        })
        .await
        .map_err(|_| ConnectionError::Unreachable)?
    }

    pub async fn write_join_request(
        &self,
        actor: &Identifier,
        input: JoinWrite,
    ) -> Result<(), ConnectionError> {
        let JoinWrite { pod, id, action } = input;
        if id.is_nil() {
            return Err(ConnectionError::InvalidWrite);
        }
        let mut args = json!({"pod": pod, "id": id});
        let tool = match &action {
            JoinAction::Request {} => "pod_join_request",
            JoinAction::Withdraw {} => "pod_join_withdraw",
            JoinAction::Approve { role } => {
                args["role"] = json!(role);
                "pod_join_approve"
            }
            JoinAction::Deny { reason } => {
                if let Some(reason) = reason {
                    if reason.len() > 256
                        || reason.trim().is_empty()
                        || reason.chars().any(char::is_control)
                    {
                        return Err(ConnectionError::InvalidWrite);
                    }
                    args["reason"] = json!(reason);
                }
                "pod_join_deny"
            }
        };
        let record: JoinRequest = self.call_tool(tool, args).await?;
        let acknowledged = match (&action, &record.state) {
            (JoinAction::Request {}, _) => &record.requester == actor,
            (
                JoinAction::Withdraw {},
                JoinState::Withdrawn {
                    actor: previous, ..
                },
            ) => &record.requester == actor && previous == actor,
            (
                JoinAction::Approve { role },
                JoinState::Approved {
                    actor: previous,
                    role: granted,
                    ..
                },
            ) => previous == actor && role == granted,
            (
                JoinAction::Deny { reason },
                JoinState::Denied {
                    actor: previous,
                    reason: original,
                    ..
                },
            ) => previous == actor && reason == original,
            _ => false,
        };
        if record.pod != pod || record.id != id || !acknowledged {
            return Err(ConnectionError::Protocol);
        }
        Ok(())
    }
}
