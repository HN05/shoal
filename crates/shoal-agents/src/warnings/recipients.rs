use shoal_ids::space_ids::SpaceId;

/// A space with a running agent, as a memory warning weighs it.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub space: SpaceId,
    /// Whether protection could stop one of its agents.
    pub stoppable: bool,
    /// What its agent holds itself; none without a reading.
    pub memory_bytes: Option<u64>,
}

/// The spaces of `candidates` protection could stop whose memory is at
/// least the average of those with a reading, or every candidate when none
/// of them has one.
pub fn heaviest(candidates: &[Candidate]) -> Vec<&SpaceId> {
    let read: Vec<(&SpaceId, u64)> = (candidates.iter())
        .filter(|candidate| candidate.stoppable)
        .filter_map(|candidate| Some((&candidate.space, candidate.memory_bytes?)))
        .collect();
    if read.is_empty() {
        return candidates
            .iter()
            .map(|candidate| &candidate.space)
            .collect();
    }
    let total: u128 = read.iter().map(|(_, bytes)| u128::from(*bytes)).sum();
    let count = read.len() as u128;
    // At least the average, compared without dividing.
    (read.into_iter())
        .filter(|(_, bytes)| u128::from(*bytes) * count >= total)
        .map(|(space, _)| space)
        .collect()
}

#[cfg(test)]
mod tests;
