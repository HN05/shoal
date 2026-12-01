//! Who a request acts for.

shoal_states::states!(
    /// Who a request acts for, and so whose forge account it acts as: the
    /// user, from the user's terminal, or an agent, as a scoped caller. An
    /// issue an agent assigns to a space stands for the agent account, and
    /// its agent then works it.
    Actor {
        User => "user",
        Agent => "agent",
    }
);
