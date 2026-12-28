//! Finds filters by their name, by what they do and by the names they have elsewhere.
use std::collections::HashMap;
use std::sync::LazyLock;

type Known = (Vec<Vec<&'static str>>, HashMap<&'static str, &'static str>);

/// Words that mean the same, and other names per filter.
static KNOWN: LazyLock<Known> = LazyLock::new(|| {
    let lines = include_str!("search.txt").lines().filter(|l| !l.starts_with('#'));
    let (mut same, mut names) = (vec![], HashMap::new());
    for l in lines {
        if let Some(words) = l.strip_prefix("= ") {
            same.push(words.split(' ').collect());
        } else if let Some((key, other)) = l.split_once(": ") {
            names.insert(key, other);
        }
    }
    (same, names)
});

fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(Into::into).collect()
}

/// How well a filter answers: words not found, then the distance of those that were. None when nothing was found.
fn rank(query: &[String], key: &str, title: &str, about: &str) -> Option<(usize, usize)> {
    let other = KNOWN.1.get(key).copied().unwrap_or_default();
    let (own, near, far) = (words(&format!("{title} {key}")), words(&format!("{title} {key} {other}")), words(about));
    // "mc temporal denoise" is MCTemporalDenoise, and "removegrain" is Remove grain.
    let whole = query.concat();
    if whole.len() > 2 && near.concat().contains(&whole) {
        return Some((0, !words(title).concat().contains(&whole) as usize));
    }
    let distance = |q: &String| {
        let same = |list: &[String]| KNOWN.0.iter().filter(|g| g.contains(&q.as_str())).flatten().any(|s| list.iter().any(|w| w.starts_with(s)));
        if own.iter().any(|w| w.contains(q.as_str())) {
            Some(0)
        } else if near.iter().any(|w| w.contains(q.as_str())) {
            Some(1)
        } else if far.iter().any(|w| w.starts_with(q.as_str())) || same(&near) {
            Some(2)
        } else {
            same(&far).then_some(3)
        }
    };
    let found: Vec<usize> = query.iter().filter_map(distance).collect();
    (!found.is_empty()).then(|| (query.len() - found.len(), found.iter().sum()))
}

/// The filters (key, title, about) that answer, best first. Where few have every word, also those with most of them.
pub fn search<T>(query: &str, filters: Vec<(T, String, String, String)>) -> Vec<T> {
    let query = words(query);
    if query.is_empty() {
        return filters.into_iter().map(|f| f.0).collect();
    }
    let mut hits: Vec<_> = filters.into_iter().filter_map(|(f, key, title, about)| Some((rank(&query, &key, &title, &about)?, f))).collect();
    hits.sort_by_key(|h| h.0);
    // Few with every word: also those with one less, and so on.
    let missing = hits.get(4).or(hits.last()).map_or(0, |h| h.0.0);
    hits.retain(|h| h.0.0 <= missing);
    hits.into_iter().map(|h| h.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_are_found_by_other_names() {
        let all = [
            ("vsdenoise.mc_degrain", "Motion-compensated denoise (MCDegrain)", "Kind: Noise."),
            ("zsmooth.TemporalSoften", "Temporal soften · zsmooth", "Kind: Noise."),
            ("zsmooth.Cnr4", "Chroma noise reduction (Cnr4) · zsmooth", "Kind: Noise."),
            ("zsmooth.RemoveGrain", "Remove grain · zsmooth", "Kind: Noise."),
            ("deflicker.Deflicker", "Deflicker", "Kind: Blocks and artefacts."),
            ("znedi3.nnedi3", "NNEDI3 field interpolation · znedi3", "Kind: Deinterlacing."),
        ];
        let find = |q: &str| search(q, all.iter().map(|(k, t, a)| (*k, k.to_string(), t.to_string(), a.to_string())).collect());
        for (query, first) in [
            ("mc temporal denoise", "vsdenoise.mc_degrain"),
            ("MCTemporalDenoise", "vsdenoise.mc_degrain"),
            ("smdegrain", "vsdenoise.mc_degrain"),
            ("motion noise", "vsdenoise.mc_degrain"),
            ("cnr2", "zsmooth.Cnr4"),
            ("chroma deflicker", "zsmooth.Cnr4"),
            ("color noise", "zsmooth.Cnr4"),
            ("deflicker", "deflicker.Deflicker"),
            ("removegrain", "zsmooth.RemoveGrain"),
            ("field nned", "znedi3.nnedi3"),
            ("temporal xyz", "zsmooth.TemporalSoften"),
        ] {
            assert_eq!(find(query).first(), Some(&first), "{query}: {:?}", find(query));
        }
        assert_eq!((find(" ").len(), find("xyz").len(), find("nnedi3").len()), (all.len(), 0, 1));
    }
}
