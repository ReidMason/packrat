/// Words that say nothing about where a thing belongs.
const IGNORED: &[&str] = &[
    // Grammar
    "a",
    "all",
    "an",
    "and",
    "are",
    "as",
    "at",
    "be",
    "but",
    "by",
    "can",
    "do",
    "for",
    "from",
    "get",
    "had",
    "has",
    "have",
    "he",
    "her",
    "his",
    "i",
    "if",
    "in",
    "into",
    "is",
    "it",
    "its",
    "me",
    "my",
    "no",
    "not",
    "of",
    "off",
    "on",
    "one",
    "or",
    "our",
    "out",
    "she",
    "so",
    "some",
    "that",
    "the",
    "their",
    "them",
    "then",
    "these",
    "they",
    "this",
    "those",
    "to",
    "too",
    "two",
    "up",
    "us",
    "use",
    "used",
    "very",
    "was",
    "we",
    "were",
    "when",
    "which",
    "will",
    "with",
    "you",
    "your",
    // Ownership and condition
    "bought",
    "broken",
    "good",
    "keep",
    "needs",
    "new",
    "old",
    "other",
    "second",
    "hand",
    "spare",
    "still",
    "thing",
    "things",
    "stuff",
    "misc",
    "various",
    "assorted",
    "missing",
    // Size, shape and amount
    "big",
    "extra",
    "full",
    "half",
    "heavy",
    "large",
    "little",
    "long",
    "medium",
    "mini",
    "pair",
    "piece",
    "set",
    "short",
    "size",
    "small",
    "tall",
    "thick",
    "thin",
    "wide",
    // Colour and material
    "black",
    "blue",
    "brown",
    "dark",
    "gold",
    "green",
    "grey",
    "gray",
    "orange",
    "pink",
    "purple",
    "red",
    "silver",
    "white",
    "yellow",
    "metal",
    "plastic",
    "steel",
    "wood",
    "wooden",
    // Generic holders and position
    "bag",
    "basket",
    "bin",
    "box",
    "case",
    "chest",
    "container",
    "crate",
    "cupboard",
    "drawer",
    "holder",
    "kit",
    "pack",
    "rack",
    "shelf",
    "storage",
    "tub",
    "unit",
    "bottom",
    "front",
    "back",
    "left",
    "middle",
    "right",
    "top",
];

const COMPOUND_ENDINGS: &[&str] = &["box", "room", "shed"];

pub struct Word {
    /// What two forms of the same word share, such as "tool" for "Tools" and "Toolbox".
    pub stem: String,
    pub text: String,
}

/// The words in `text` that say what a thing is.
pub fn of(text: &str) -> impl Iterator<Item = Word> + '_ {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’')
        .map(|word| {
            let word = word.to_lowercase();
            let word = word.trim_matches(['\'', '’']);
            let word = word
                .strip_suffix("'s")
                .or(word.strip_suffix("’s"))
                .unwrap_or(word);
            word.to_string()
        })
        .filter(|word| word.chars().count() > 1 && !word.starts_with(|c: char| c.is_numeric()))
        .filter(|word| !is_ignored(word))
        .filter_map(|text| {
            let stem = stem(&text);
            (!is_ignored(&stem)).then_some(Word { stem, text })
        })
}

fn is_ignored(word: &str) -> bool {
    IGNORED.contains(&word)
}

fn stem(word: &str) -> String {
    let singular = singular(word);
    for ending in COMPOUND_ENDINGS {
        if let Some(rest) = singular.strip_suffix(ending)
            && rest.chars().count() > 2
        {
            return rest.to_string();
        }
    }
    singular
}

fn singular(word: &str) -> String {
    match word {
        "knives" => return "knife".into(),
        "shelves" => return "shelf".into(),
        "scarves" => return "scarf".into(),
        "leaves" => return "leaf".into(),
        _ => {}
    }
    if word.chars().count() < 4 {
        return word.to_string();
    }
    if let Some(rest) = word.strip_suffix("ies").filter(|rest| rest.len() > 2) {
        return format!("{rest}y");
    }
    for ending in ["sses", "shes", "ches", "xes"] {
        if word.ends_with(ending) {
            return word[..word.len() - 2].to_string();
        }
    }
    if word.ends_with('s') && !["ss", "us", "is"].iter().any(|e| word.ends_with(e)) {
        return word[..word.len() - 1].to_string();
    }
    word.to_string()
}
