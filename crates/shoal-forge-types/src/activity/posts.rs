use shoal_time::UnixTime;

use crate::activity::view::{Comment, Details, ReviewComment};

/// A post of an issue or PR: its body, post 1, or one of its comments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Post<'a> {
    Body,
    Comment(&'a Comment),
    ReviewComment(&'a ReviewComment),
}

/// Where a comment sits in [`Details`].
#[derive(Clone, Copy)]
enum Place {
    Comment(usize),
    ReviewComment { review: usize, comment: usize },
}

impl Details {
    /// Number the comments and review comments as posts from 2, after
    /// the body, in the order they were posted. A review comment counts
    /// from its review's submission, since a forge shows a drafted comment
    /// only then, so a submitted review appends its comments rather than
    /// renumbering later posts. A forge time that does not parse sorts
    /// first, and comments posted in the same second keep the order the
    /// forge listed them in, comments before review comments.
    pub fn number_posts(&mut self) {
        let mut places = Vec::new();
        for (index, comment) in self.comments.iter().flatten().enumerate() {
            places.push((made(&comment.created_at), Place::Comment(index)));
        }
        for (review, listed) in self.reviews.iter().flatten().enumerate() {
            let submitted = made(&listed.submitted_at);
            for (comment, made_in) in listed.comments.iter().enumerate() {
                let place = Place::ReviewComment { review, comment };
                places.push((made(&made_in.created_at).max(submitted), place));
            }
        }
        places.sort_by_key(|(made, _)| *made);
        for ((_, place), number) in places.into_iter().zip(2..) {
            match place {
                Place::Comment(index) => {
                    if let Some(comments) = &mut self.comments {
                        comments[index].post = Some(number);
                    }
                }
                Place::ReviewComment { review, comment } => {
                    if let Some(reviews) = &mut self.reviews {
                        reviews[review].comments[comment].post = Some(number);
                    }
                }
            }
        }
    }

    /// The post `number`, once [`Details::number_posts`] numbered them.
    pub fn post(&self, number: u32) -> Option<Post<'_>> {
        if number == 1 {
            return Some(Post::Body);
        }
        let comment = (self.comments.iter().flatten())
            .find(|comment| comment.post == Some(number))
            .map(Post::Comment);
        comment.or_else(|| {
            (self.reviews.iter().flatten())
                .flat_map(|review| &review.comments)
                .find(|comment| comment.post == Some(number))
                .map(Post::ReviewComment)
        })
    }
}

fn made(created_at: &str) -> Option<UnixTime> {
    UnixTime::from_rfc3339(created_at)
}

#[cfg(test)]
mod tests;
