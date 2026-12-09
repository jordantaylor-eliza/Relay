use relay_schema::{Identifier, Lease, Message};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use time::format_description::well_known::Rfc3339;
use uuid::Uuid;

use crate::{
    transport::{ConnectionError, RelayClient},
    views::{PodId, Roster, WorkerState},
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct WriteRequest<T> {
    pub session_id: Uuid,
    pub input: T,
}

pub(crate) fn write_request<T: DeserializeOwned>(
    request: Value,
) -> Result<WriteRequest<T>, ConnectionError> {
    serde_json::from_value(request).map_err(|_| ConnectionError::InvalidWrite)
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct SendMessage {
    pub pod: PodId,
    pub id: Uuid,
    pub to: Vec<Identifier>,
    pub body: String,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub pod: PodId,
    pub id: Uuid,
    pub parent: Uuid,
    pub to: Vec<Identifier>,
    pub body: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Steer {
    pub pod: PodId,
    pub id: Uuid,
    pub stream: Identifier,
    pub body: String,
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Handoff {
    pub pod: PodId,
    pub id: Uuid,
    pub stream: Identifier,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<[Identifier; 1]>,
    #[serde(default)]
    pub all: bool,
    pub body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claim {
    pub pod: PodId,
    pub id: Uuid,
}

#[derive(Serialize)]
pub struct ClaimReceipt {
    pub expires_at: String,
    pub epoch: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkerTarget {
    pub pod: PodId,
    pub agent: Identifier,
}

impl RelayClient {
    pub async fn send(&self, input: SendMessage) -> Result<(), ConnectionError> {
        validate_addressing(&input.to)?;
        self.write_message("send", input.id, &input.body, &input)
            .await
    }

    pub async fn reply(&self, input: Reply) -> Result<(), ConnectionError> {
        validate_addressing(&input.to)?;
        self.write_message("reply", input.id, &input.body, &input)
            .await
    }

    pub async fn steer(&self, input: Steer) -> Result<(), ConnectionError> {
        self.write_message("steer", input.id, &input.body, &input)
            .await
    }

    pub async fn handoff(&self, input: Handoff) -> Result<(), ConnectionError> {
        if input.all == input.to.is_some() {
            return Err(ConnectionError::InvalidWrite);
        }
        self.write_message("handoff", input.id, &input.body, &input)
            .await
    }

    pub async fn claim(
        &self,
        actor: &Identifier,
        input: Claim,
    ) -> Result<ClaimReceipt, ConnectionError> {
        let lease: Lease = self
            .call_tool(
                "claim",
                json!({"action": "claim", "pod": input.pod, "id": input.id}),
            )
            .await?;
        if lease.holder.as_ref() != Some(actor) {
            return Err(ConnectionError::Protocol);
        }
        Ok(ClaimReceipt {
            expires_at: lease
                .expires_at
                .format(&Rfc3339)
                .map_err(|_| ConnectionError::Protocol)?,
            epoch: lease.epoch.to_string(),
        })
    }

    pub async fn grant_worker(&self, target: WorkerTarget) -> Result<(), ConnectionError> {
        self.update_worker("pod_grant", target, WorkerState::Active)
            .await
    }

    pub async fn revoke_worker(&self, target: WorkerTarget) -> Result<(), ConnectionError> {
        self.update_worker("pod_revoke", target, WorkerState::Revoked)
            .await
    }

    async fn write_message(
        &self,
        tool: &str,
        id: Uuid,
        body: &str,
        input: &impl Serialize,
    ) -> Result<(), ConnectionError> {
        if body.trim().is_empty() {
            return Err(ConnectionError::InvalidWrite);
        }
        let message: Message = self.call_tool(tool, arguments(input)?).await?;
        if message.id != id {
            return Err(ConnectionError::Protocol);
        }
        Ok(())
    }

    async fn update_worker(
        &self,
        tool: &str,
        target: WorkerTarget,
        state: WorkerState,
    ) -> Result<(), ConnectionError> {
        let roster: Roster = self.call_tool(tool, arguments(&target)?).await?;
        if roster.id != target.pod
            || !roster
                .workers
                .iter()
                .any(|worker| worker.agent == target.agent && worker.state == state)
        {
            return Err(ConnectionError::Protocol);
        }
        Ok(())
    }
}

fn validate_addressing(to: &[Identifier]) -> Result<(), ConnectionError> {
    if to.is_empty() {
        return Err(ConnectionError::InvalidWrite);
    }
    Ok(())
}

fn arguments(input: &impl Serialize) -> Result<Value, ConnectionError> {
    serde_json::to_value(input).map_err(|_| ConnectionError::InvalidWrite)
}
