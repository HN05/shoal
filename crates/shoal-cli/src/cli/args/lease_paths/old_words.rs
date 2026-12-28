//! The kind words `acquire` and `release` took before paths, which agents
//! started before an upgrade still know.
use shoal_selectors::LeaseKind;

/// Options without a value, after which a word is still what is named.
const FLAGS: [&str; 5] = ["--queue", "--clean", "--yes", "--json", "--text"];

/// The command with a path for one in `args` that names a lease by its kind
/// word, such as `shoal acquire ports/web` for `acquire port web`. The path
/// names no more than the old command did.
pub fn with_path<'a>(args: impl IntoIterator<Item = &'a str>) -> Option<String> {
    let mut words = (args.into_iter()).skip_while(|word| !matches!(*word, "acquire" | "release"));
    let command = words.next()?;
    let kind = words.next()?;
    let given = Given::of(words);
    let path = match kind {
        "hold" => given.item.unwrap_or("s3/t2").to_owned(),
        "port" => under(LeaseKind::Ports, [given.item, None]),
        "secret" => under(LeaseKind::Secrets, [given.item, None]),
        "sim" => under(LeaseKind::Sims, [given.name, None]),
        "resource" => under(LeaseKind::Resources, given.in_pool()),
        "repo" => under(LeaseKind::Repos, given.in_pool()),
        _ => return None,
    };
    Some(format!("shoal {command} {path}"))
}

/// What an old command gave after its kind word.
#[derive(Default)]
struct Given<'a> {
    item: Option<&'a str>,
    /// The value of `--name`.
    name: Option<&'a str>,
}

impl<'a> Given<'a> {
    fn of(mut words: impl Iterator<Item = &'a str>) -> Self {
        let mut given = Self::default();
        while let Some(word) = words.next() {
            if word == "--name" {
                given.name = words.next();
            } else if let Some(name) = word.strip_prefix("--name=") {
                given.name = Some(name);
            } else if !word.starts_with('-') {
                given.item = given.item.or(Some(word));
            } else if !FLAGS.contains(&word) && !word.contains('=') {
                words.next();
            }
        }
        given
    }

    fn in_pool(&self) -> [Option<&'a str>; 2] {
        let pool = self.item.or(self.name.map(|_| "POOL"));
        [pool, self.name]
    }
}

fn under(kind: LeaseKind, names: [Option<&str>; 2]) -> String {
    let mut path = kind.to_string();
    for name in names.into_iter().flatten() {
        path.push('/');
        path.push_str(name);
    }
    path
}

#[cfg(test)]
mod tests;
