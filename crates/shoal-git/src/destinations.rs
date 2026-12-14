use std::path::Path;

use anyhow::Result;

pub async fn fetch_url(repo: &Path, remote: &str) -> Result<String> {
    let url = crate::run(repo, &["ls-remote", "--get-url", "--", remote]).await?;
    Ok(url.trim_end().to_owned())
}

pub async fn push_urls(repo: &Path, remote: &str) -> Result<Vec<String>> {
    // Git can push to an inherited remote that `remote get-url` refuses.
    if crate::configured_remote_url(repo, remote).await?.is_some() {
        return crate::remote_push_urls(repo, remote).await;
    }
    let explicit = crate::config_values(repo, &format!("remote.{remote}.pushurl")).await?;
    if !explicit.is_empty() {
        return rewritten_urls(repo, &explicit).await;
    }
    let mut urls = crate::config_values(repo, &format!("remote.{remote}.url")).await?;
    if urls.is_empty() {
        urls.push(remote.to_owned());
    }
    let rules = crate::remote_urls(repo).await?.push_rewrites;
    let pushed = push_rewrites(&urls, &rules);
    if pushed.is_empty() {
        rewritten_urls(repo, &urls).await
    } else {
        Ok(pushed)
    }
}

async fn rewritten_urls(repo: &Path, urls: &[String]) -> Result<Vec<String>> {
    let mut rewritten = Vec::new();
    for url in urls {
        rewritten.push(fetch_url(repo, url).await?);
    }
    Ok(rewritten)
}

fn push_rewrites(urls: &[String], rules: &[(String, String)]) -> Vec<String> {
    urls.iter()
        .filter_map(|url| {
            let (base, prefix) = rules
                .iter()
                .filter(|(_, prefix)| url.starts_with(prefix))
                .min_by_key(|(_, prefix)| std::cmp::Reverse(prefix.len()))?;
            Some(format!("{base}{}", &url[prefix.len()..]))
        })
        .collect()
}
