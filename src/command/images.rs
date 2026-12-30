//! Images and caches: `cardboard image` and `cardboard cache`.

use super::*;

/// `cardboard image`: what boxes stand on.
pub fn images(words: &[String]) -> Result<i32, String> {
    match words {
        [verb, name, flag, from] if verb == "add" && flag == "--from" => {
            image::add(name, from)?;
            say(&format!("image: {name}"));
        }
        [verb, name, flag, of, rest @ ..]
            if verb == "add" && flag == "--from-box" && (rest.is_empty() || rest == ["--with-home"]) =>
        {
            let left_out = boxes::as_image(of, image::claimed(name)?, !rest.is_empty(), None)?;
            say(&format!("image: {name}"));
            if left_out {
                eprintln!("what {of} holds in its home folder is not in the image; --with-home puts it there");
            }
        }
        [verb, name, flag, to] if verb == "save" && flag == "--to" => {
            image::save(name, to)?;
            if !image::home(name)?.is_empty() {
                eprintln!("what {name} has of a box's home folder is not in the archive");
            }
            if to != "-" && Path::new(to).is_file() {
                say(&format!("saved: {name}, to {to}"));
            }
        }
        [verb, image, rest @ ..]
            if verb == "pull"
                && rest.chunks(2).all(|two| two.len() == 2 && ["--as", "--signed-by"].contains(&two[0].as_str()))
                && rest.len() <= 4
                && (rest.len() < 4 || rest[0] != rest[2]) =>
        {
            let given = |option: &str| rest.chunks(2).find(|two| two[0] == option).map(|two| &two[1]);
            let key = given("--signed-by").map(|file| cardboard::signed::Key::read(file)).transpose()?;
            let reference = cardboard::fetch::Reference::read(image)?;
            let fits = cardboard::store::named("an image", image).is_ok();
            let name = given("--as").cloned().unwrap_or(if fits { image.clone() } else { reference.short() });
            image::pull(&name, &reference, image, key.as_ref())?;
            say(&format!("image: {name}"));
        }
        [verb, name, to] if verb == "push" => {
            let reference = cardboard::fetch::Reference::read(to)?;
            if !to.split_once('/').is_some_and(|(host, _)| host.contains(['.', ':']) || host == "localhost") {
                return Err(format!("`{to}` names no registry: write its host first, as ghcr.io/me/tools:1"));
            }
            let sum = image::push(name, &reference)?;
            say(&format!("pushed: {to}@{sum}"));
        }
        [verb, rest @ ..] if verb == "list" && (rest.is_empty() || rest == ["--json"]) => {
            let all = image::all()?;
            if all.is_empty() && rest.is_empty() {
                eprintln!("no image is here: `cardboard image pull ubuntu:26.04` fetches one");
            }
            for i in all {
                say(&match rest.is_empty() {
                    true => {
                        let over = i.over.map_or(String::new(), |over| format!(", over {over}"));
                        let signed = i.signed_by.map_or(String::new(), |key| format!(", signed by the key {key}"));
                        format!("{}  {}  from {}{over}{signed}", i.name, i.made, i.from)
                    }
                    false => told(serde_json::json!({"name": i.name, "made": i.made, "from": i.from,
                        "checksum": i.checksum, "signed_by": i.signed_by, "over": i.over, "home": i.home.then_some(true)})),
                });
            }
        }
        [verb, names @ ..] if verb == "drop" && !names.is_empty() => {
            drops_all(names)?;
        }
        _ => {
            return Err(write_it_as("image"));
        }
    }
    Ok(0)
}

/// Removes several images. One that another of them stands on goes after that one, in whatever order they are named, and what
/// keeps any of them is said for each.
fn drops_all(names: &[String]) -> Result<(), String> {
    if let Some(option) = names.iter().find(|name| name.starts_with('-')) {
        return Err(does_not_know(option, "image drop"));
    }
    let mut left: Vec<(&String, Option<String>)> = vec![];
    for name in names {
        if !left.iter().any(|(one, _)| *one == name) {
            left.push((name, None));
        }
    }
    while !left.is_empty() {
        let before = left.len();
        left.retain_mut(|(name, why)| match image::drop(name) {
            Ok(()) => {
                say(&format!("dropped: the image {name}"));
                false
            }
            Err(e) => {
                let is_there = image::found(name).is_ok();
                *why = why.take().filter(|_| !is_there).or(Some(e));
                true
            }
        });
        if left.len() == before {
            return Err(left.into_iter().filter_map(|(_, why)| why).collect::<Vec<_>>().join("\ncardboard: "));
        }
    }
    Ok(())
}

/// `cardboard cache`: what boxes share of what they fetched.
pub fn caches(words: &[String]) -> Result<i32, String> {
    match words {
        [verb, cache, flag, name] if verb == "add" && flag == "--from-box" => match boxes::add_to_cache(cache, name)? {
            true => say(&format!("cache: {cache}, with what {name} added")),
            false => eprintln!("{name} has added nothing to the cache {cache}"),
        },
        [verb, rest @ ..] if verb == "list" && (rest.is_empty() || rest == ["--json"]) => {
            let all = boxes::caches()?;
            if all.is_empty() && rest.is_empty() {
                eprintln!(
                    "no cache holds anything: `cardboard cache add npm --from-box NAME` puts what a box fetched into one"
                );
            }
            for cache in all {
                let mb = (boxes::cache_takes(&cache)? as f64 / 104_857.6).round() / 10.0;
                say(&match rest.is_empty() {
                    true => format!("{}  {}  {mb:.1} MB", cache.name, cache.when),
                    false => told(serde_json::json!({"name": cache.name, "when": cache.when, "mb": mb})),
                });
            }
        }
        [verb, cache] if verb == "drop" => {
            boxes::drop_cache(cache)?;
            say(&format!("dropped: the cache {cache}"));
        }
        _ => {
            return Err(write_it_as("cache"));
        }
    }
    Ok(0)
}
