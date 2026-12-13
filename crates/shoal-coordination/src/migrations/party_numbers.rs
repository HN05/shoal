use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::Result;
use serde_json::{Value, json};
use shoal_store::Key;
use shoal_store::schema::Sources;

/// The number each space here that takes part in a thread gives it, other
/// than the space the thread is numbered in: its holders now and before,
/// the spaces that passed its opener's role on, and those that linked it,
/// in that order, each with the next number its sequence holds free.
pub(super) fn derive(sources: &Sources<'_>) -> Result<Vec<(Key, Value)>> {
    let spaces = spaces(sources)?;
    let mut held = held_numbers(sources, &spaces)?;
    let parties = parties(sources)?;
    let mut derived = Vec::new();
    for thread in sources.records("thread_states")? {
        let (Some(id), Some(opened_in)) = (thread["id"].as_i64(), thread["space_id"].as_str())
        else {
            continue;
        };
        let mut numbered = BTreeSet::from([opened_in]);
        let joined = (parties.get(&id).into_iter().flatten())
            .filter(|space| spaces.contains_key(space.as_str()));
        for space in joined {
            if !numbered.insert(space.as_str()) {
                continue;
            }
            let taken = held.entry(space.to_owned()).or_default();
            let number = shoal_ids::numbers::smallest_free(taken.iter().copied());
            taken.insert(number);
            let key = Key::of(&[space, &number.to_string()]);
            derived.push((
                key,
                json!({ "space_id": space, "number": number, "thread_id": id }),
            ));
        }
    }
    Ok(derived)
}

/// Each numbered space here by its ID, with its number; space 0, the
/// user's, numbers no thread.
fn spaces(sources: &Sources<'_>) -> Result<HashMap<String, u64>> {
    let spaces = sources.records("spaces")?;
    Ok((spaces.iter())
        .filter_map(|space| Some((space["id"].as_str()?.to_owned(), space["number"].as_u64()?)))
        .filter(|(_, number)| *number != 0)
        .collect())
}

/// The numbers each space's threads and approval requests hold.
fn held_numbers(
    sources: &Sources<'_>,
    spaces: &HashMap<String, u64>,
) -> Result<HashMap<String, BTreeSet<u64>>> {
    let by_number: HashMap<u64, &str> = (spaces.iter())
        .map(|(id, number)| (*number, id.as_str()))
        .collect();
    let mut held: HashMap<String, BTreeSet<u64>> = HashMap::new();
    let mut hold = |space: Option<u64>, item: Option<u64>| {
        if let (Some(id), Some(item)) = (space.and_then(|space| by_number.get(&space)), item) {
            held.entry((*id).to_owned()).or_default().insert(item);
        }
    };
    for thread in sources.records("threads")? {
        hold(thread["space_number"].as_u64(), thread["number"].as_u64());
    }
    for request in sources.records("access_requests")? {
        let number = &request["number"];
        hold(number["space_number"].as_u64(), number["item"].as_u64());
    }
    Ok(held)
}

/// The spaces that take part in each thread besides the one it is
/// numbered in, in the order the module says, with repeats.
fn parties(sources: &Sources<'_>) -> Result<BTreeMap<i64, Vec<String>>> {
    let mut parties: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut add = |thread: Option<i64>, space: Option<&str>| {
        if let (Some(thread), Some(space)) = (thread, space) {
            parties.entry(thread).or_default().push(space.to_owned());
        }
    };
    for thread in sources.records("thread_states")? {
        add(thread["id"].as_i64(), thread["opener_id"].as_str());
        add(thread["id"].as_i64(), thread["holder_id"].as_str());
    }
    for holder in sources.records("thread_holders")? {
        add(holder["thread_id"].as_i64(), holder["space_id"].as_str());
    }
    for post in sources.records("thread_posts")? {
        let forwards_opener = post["forwards"] == json!(true) && post["side"] == json!("opener");
        if forwards_opener {
            add(post["thread_id"].as_i64(), post["sender_id"].as_str());
        }
    }
    for link in sources.records("thread_links")? {
        add(link["thread_id"].as_i64(), link["space_id"].as_str());
    }
    Ok(parties)
}
