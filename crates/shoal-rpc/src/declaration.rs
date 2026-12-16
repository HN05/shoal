//! What declares a public method: its parameters type, which names the
//! method and the `shoal-client` operation it calls, and its result.
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Serialize, de::DeserializeOwned};
use shoal_client::connection::Daemon;
use shoal_protocol::protocol::ErrorCode;

use crate::session::Context;

/// Whether a method only reads, which a cancellation may interrupt, or
/// changes something, which runs to its end once dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Read,
    Write,
}

/// The notifications a method starts sending, such as a subscription's
/// updates, after its reply.
#[derive(Clone, Copy)]
pub struct Notification {
    pub name: &'static str,
    pub params: fn(&mut SchemaGenerator) -> Schema,
}

impl Notification {
    pub const fn of<T: JsonSchema>(name: &'static str) -> Self {
        Self {
            name,
            params: schema_of::<T>,
        }
    }
}

fn schema_of<T: JsonSchema>(generator: &mut SchemaGenerator) -> Schema {
    generator.subschema_for::<T>()
}

/// A method's parameters, by name, whose doc comment describes the method.
pub trait Declaration: DeserializeOwned + JsonSchema + Send + 'static {
    /// `shoal/<subject>/<operation>`.
    const NAME: &'static str;
    /// The `shoal-client` operation it calls, as a Rust path; none for the
    /// lifecycle method the session answers itself.
    const CLIENT: Option<&'static str>;
    const EFFECT: Effect;
    /// The parameter naming the entity it acts on, if any.
    const TARGET: Option<&'static str> = None;
    /// The failure codes its operation reports besides those every method
    /// may report.
    const ERRORS: &'static [ErrorCode] = &[];
    const NOTIFICATION: Option<Notification> = None;
    type Result: Serialize + JsonSchema + Send;
}

/// A method the session dispatches to its handler.
pub trait Method: Declaration {
    fn call<D: Daemon + Clone + Send + Sync + 'static>(
        self,
        context: &Context<D>,
    ) -> impl Future<Output = anyhow::Result<Self::Result>> + Send;
}

/// What walks the declared methods, in the order [`crate::methods::each`]
/// lists them.
pub trait Visit {
    fn declared<M: Declaration>(&mut self);

    fn method<M: Method>(&mut self) {
        self.declared::<M>();
    }
}
