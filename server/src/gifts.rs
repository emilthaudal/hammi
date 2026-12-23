//! Which treasure Hammi finds as the daily gift, and which one a visitor from the Meadow brings.

/// In the order they were added, because an older app only knows the first ones.
const DAILY: [&str; 20] = [
    "acorn", "sunflower", "pebble", "clover", "feather", "button", "shell", "ribbon", "star", "key", "berry", "leaf",
    "marble", "bell", "heartstone", "crown", "mushroom", "teacup", "pinwheel", "lantern",
];
/// Only visitors bring these.
const FROM_VISITORS: [&str; 4] = ["daisychain", "pinecone", "nest", "dandelion"];
/// How many an app from before there were more knows.
const FIRST: usize = 16;
const RARE: &str = "crown";
const RARE_CHANCE: f64 = 0.02;
const FAVOUR_UNFOUND: f64 = 0.7;

pub fn pretty_name(item: &str) -> &'static str {
    match item {
        "acorn" => "an acorn",
        "sunflower" => "a sunflower",
        "pebble" => "a shiny pebble",
        "clover" => "a four-leaf clover",
        "feather" => "a soft feather",
        "button" => "a little button",
        "shell" => "a seashell",
        "ribbon" => "a ribbon",
        "star" => "a tiny star",
        "key" => "a tiny key",
        "berry" => "a berry",
        "leaf" => "an autumn leaf",
        "marble" => "a marble",
        "bell" => "a little bell",
        "heartstone" => "a heart-shaped stone",
        "crown" => "a golden crown",
        "mushroom" => "a spotted mushroom",
        "teacup" => "a tiny teacup",
        "pinwheel" => "a pinwheel",
        "lantern" => "a little lantern",
        "daisychain" => "a daisy chain",
        "pinecone" => "a pine cone",
        "nest" => "an old bird's nest",
        "dandelion" => "a dandelion clock",
        _ => "something",
    }
}

/// Pick a daily gift that an app that knows the first `known` treasures can show.
/// `roll` yields uniform numbers in [0, 1).
pub fn daily(found: &[String], known: Option<usize>, roll: &mut dyn FnMut() -> f64) -> &'static str {
    if roll() < RARE_CHANCE {
        return RARE;
    }
    let known = known.unwrap_or(FIRST).clamp(FIRST, DAILY.len());
    let common: Vec<&'static str> = DAILY[..known].iter().copied().filter(|t| *t != RARE).collect();
    pick(&common, found, roll)
}

pub fn from_visitor(found: &[String], roll: &mut dyn FnMut() -> f64) -> &'static str {
    pick(&FROM_VISITORS, found, roll)
}

/// One of `common`, rather one that isn't in the treasure box yet.
fn pick(common: &[&'static str], found: &[String], roll: &mut dyn FnMut() -> f64) -> &'static str {
    let unfound: Vec<&'static str> = common.iter().copied().filter(|t| !found.iter().any(|f| f == t)).collect();
    let pool = if !unfound.is_empty() && roll() < FAVOUR_UNFOUND { &unfound } else { common };
    let i = (roll() * pool.len() as f64) as usize;
    pool[i.min(pool.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crown_is_rare_and_unfound_items_are_favoured() {
        assert_eq!(daily(&[], None, &mut || 0.0), "crown");

        let found: Vec<String> = DAILY.iter().filter(|t| **t != "marble").map(|t| t.to_string()).collect();
        let mut rolls = [0.5, 0.1, 0.9].into_iter();
        assert_eq!(daily(&found, Some(24), &mut || rolls.next().unwrap()), "marble");
    }

    #[test]
    fn an_older_app_only_gets_what_it_can_show_and_visitors_bring_their_own() {
        // With this last roll, the last one of whatever there is to choose from.
        let last = |known| {
            let mut rolls = [0.5, 0.9, 0.999].into_iter();
            daily(&[], known, &mut || rolls.next().unwrap())
        };
        assert_eq!((last(None), last(Some(24)), last(Some(0))), ("heartstone", "lantern", "heartstone"));
        assert_eq!(from_visitor(&["daisychain".into()], &mut || 0.0), "pinecone");
        assert!(!FROM_VISITORS.iter().any(|t| DAILY.contains(t)));
    }
}
