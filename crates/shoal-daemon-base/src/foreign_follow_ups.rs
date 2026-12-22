//! The follow-ups a subsystem's writer returns in another subsystem's
//! transaction. The consumer holds them among its own without naming their
//! type and hands them back to the provider's interface after the commit, as
//! `docs/design/daemon.md#transactions` describes.
use std::any::Any;
use std::fmt;

/// The follow-ups of a provider's writer, which only the provider reads.
#[must_use]
pub struct ForeignFollowUps(Box<dyn FollowUpValue>);

trait FollowUpValue: Any + fmt::Debug + Send {
    fn equals(&self, other: &dyn FollowUpValue) -> bool;
}

impl<T: Any + fmt::Debug + PartialEq + Send> FollowUpValue for T {
    fn equals(&self, other: &dyn FollowUpValue) -> bool {
        (other as &dyn Any).downcast_ref::<T>() == Some(self)
    }
}

impl ForeignFollowUps {
    pub fn new<T: Any + fmt::Debug + PartialEq + Send>(follow_ups: T) -> Self {
        Self(Box::new(follow_ups))
    }

    /// The provider's follow-ups, or `self` when they are of another type.
    pub fn into_inner<T: Any>(self) -> Result<T, Self> {
        if !(&*self.0 as &dyn Any).is::<T>() {
            return Err(self);
        }
        let any: Box<dyn Any> = self.0;
        Ok(*any.downcast().expect("the type was checked"))
    }
}

impl PartialEq for ForeignFollowUps {
    fn eq(&self, other: &Self) -> bool {
        self.0.equals(&*other.0)
    }
}

impl fmt::Debug for ForeignFollowUps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

#[cfg(test)]
mod tests;
