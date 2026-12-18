/* ***
 *
 * Hyphos
 *
 * SPDX-License-Identifier: Apache-2.0
 *
 * ***
 */

// Typed USB discovery and node handles.

/* === Modules === */

/* === Re-Exports === */

/* === Imports === */

// Standard Library Imports

// Third Party Imports

// Local Imports
use crate::{DeviceSelector, Error, GatewayNode, NodeHandle, Result, kinds};
use hyphos_protocol::node::NodeInfo;

/* === Constants === */

/* === Macros === */

/* === Type Aliases === */

/* === Structs === */

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredNode {
    pub info: NodeInfo,

    pub port: String,
}

/* === Enums === */

#[derive(Clone)]
pub enum ConnectedNode {
    Gateway(GatewayNode),

    /// Any other node, driven by name through the operations its descriptor reports.
    Generic(NodeHandle),
}

/* === Traits === */

/* === Implementations === */

impl DiscoveredNode {
    #[must_use]
    pub fn kind(&self) -> &str {
        self.info.identifier()
    }

    pub async fn connect(&self) -> Result<ConnectedNode> {
        let node = NodeHandle::connect(DeviceSelector::Port(self.port.clone())).await?;
        let info = node.describe().await?.info;
        if info.id != self.info.id || info.identifier != self.info.identifier {
            return Err(Error::InvalidArgument("the selected USB node changed"));
        }
        Ok(ConnectedNode::from_verified(node, info.identifier()))
    }
}

impl ConnectedNode {
    pub(crate) fn from_verified(node: NodeHandle, kind: &str) -> Self {
        match kind {
            kinds::GATEWAY => Self::Gateway(GatewayNode::new(node)),
            _ => Self::Generic(node),
        }
    }

    #[must_use]
    pub const fn node(&self) -> &NodeHandle {
        match self {
            Self::Gateway(node) => node.node(),
            Self::Generic(node) => node,
        }
    }
}

/* === Public Functions === */

/// Every attached node that answers, in ID order, each probed at the same time.
///
/// A device that does not answer is logged and left out; the call fails only when none of the attached devices answers.
pub async fn discover() -> Result<Vec<DiscoveredNode>> {
    let mut nodes = Vec::new();
    let mut failure = None;
    for (device, outcome) in NodeHandle::probe_all(crate::usb_devices()?).await {
        match outcome {
            Ok((node, description)) => {
                node.close().await;
                nodes.push(DiscoveredNode {
                    info: description.info,
                    port: device.port,
                });
            }
            Err(error) => failure = failure.or(Some(error)),
        }
    }
    match failure {
        Some(error) if nodes.is_empty() => Err(error),
        _ => Ok(nodes),
    }
}

/// The connected nodes whose metadata identifier, such as `hyphos.gateway`, is `identifier`.
pub async fn discover_identifier(identifier: &str) -> Result<Vec<DiscoveredNode>> {
    Ok(discover().await?.into_iter().filter(|node| node.kind() == identifier).collect())
}

/* === Private Functions === */

/* === Tests === */
