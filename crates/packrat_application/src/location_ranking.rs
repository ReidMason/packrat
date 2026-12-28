mod words;

use std::collections::HashSet;
use std::fmt;

use packrat_domain::asset::{AssetDescription, AssetId, AssetName};
use packrat_domain::tag::TagName;

use crate::asset_with_tags::AssetWithTags;
use words::Word;

const MAX_SUGGESTIONS: usize = 3;
const MAX_REASONS: usize = 2;
const MIN_SCORE: f64 = 0.2;
const MIN_SHARE_OF_BEST: f64 = 0.25;

const TAG_WEIGHT: f64 = 3.0;
const WORD_WEIGHT: f64 = 1.0;
const DESCRIPTION_WORD: f64 = 0.4;

const OWN_TAG: f64 = 0.8;
const OWN_NAME: f64 = 0.9;
const OWN_DESCRIPTION: f64 = 0.5;

/// The details of an asset that needs a location. `id` is set when the asset already exists.
#[derive(Debug, Default, Clone)]
pub struct AssetProfile {
    pub id: Option<AssetId>,
    pub name: String,
    pub description: Option<AssetDescription>,
    pub tags: Vec<TagName>,
}

#[derive(Debug, PartialEq, Clone)]
pub struct LocationSuggestion {
    pub id: AssetId,
    pub name: AssetName,
    /// Strongest first, never empty.
    pub reasons: Vec<LocationReason>,
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub enum LocationReason {
    HoldsTagged { tag: String, count: usize },
    Tagged { tag: String },
    NameMatches { word: String },
    DescriptionMatches { word: String },
    HoldsMatching { word: String, count: usize },
    Holds { name: String },
}

impl fmt::Display for LocationReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HoldsTagged { tag, count: 1 } => write!(f, "Holds 1 thing tagged {tag}"),
            Self::HoldsTagged { tag, count } => write!(f, "Holds {count} things tagged {tag}"),
            Self::Tagged { tag } => write!(f, "Tagged {tag}"),
            Self::NameMatches { word } => write!(f, "Name matches “{word}”"),
            Self::DescriptionMatches { word } => write!(f, "Description mentions “{word}”"),
            Self::HoldsMatching { word, count } => {
                write!(f, "Holds {count} things matching “{word}”")
            }
            Self::Holds { name } => write!(f, "Holds {name}"),
        }
    }
}

/// Ranks the containers among `assets` by how well they suit `profile`, best first. Leaves out
/// weak matches, so an empty result means there is no good one. Never returns the asset itself or
/// anything inside it.
pub fn rank_locations(profile: &AssetProfile, assets: &[AssetWithTags]) -> Vec<LocationSuggestion> {
    rank(profile, &candidates(profile.id, assets))
}

/// Ranks locations as `rank_locations` does, for many assets that do not exist yet. Prepares the
/// containers once.
pub(crate) struct NewAssetRanking<'a>(Vec<Candidate<'a>>);

impl<'a> NewAssetRanking<'a> {
    pub fn new(assets: &'a [AssetWithTags]) -> Self {
        Self(candidates(None, assets))
    }

    pub fn rank(&self, profile: &AssetProfile) -> Vec<LocationSuggestion> {
        rank(profile, &self.0)
    }
}

fn rank(profile: &AssetProfile, candidates: &[Candidate]) -> Vec<LocationSuggestion> {
    let wanted_tags = wanted_tags(profile);
    let wanted_words = wanted_words(profile);

    let tag_evidence: Vec<Vec<Evidence>> = wanted_tags
        .iter()
        .map(|tag| candidates.iter().map(|c| c.tag_evidence(tag)).collect())
        .collect();
    let word_evidence: Vec<Vec<Evidence>> = wanted_words
        .iter()
        .map(|wanted| {
            candidates
                .iter()
                .map(|c| {
                    let by_shared_tag = wanted_tags.iter().any(|tag| {
                        c.has_tag(tag) && words::of(tag).any(|w| w.stem == wanted.word.stem)
                    });
                    if by_shared_tag {
                        Evidence::default()
                    } else {
                        c.word_evidence(&wanted.word)
                    }
                })
                .collect()
        })
        .collect();
    let tag_specificity: Vec<f64> = tag_evidence.iter().map(|e| specificity(e)).collect();
    let word_specificity: Vec<f64> = word_evidence.iter().map(|e| specificity(e)).collect();

    let mut scored: Vec<(f64, LocationSuggestion)> = candidates
        .iter()
        .enumerate()
        .filter_map(|(i, candidate)| {
            let tags: Vec<Match> = tag_evidence
                .iter()
                .zip(&tag_specificity)
                .filter_map(|(e, s)| e[i].weighted(TAG_WEIGHT * s))
                .collect();
            let words: Vec<Match> = word_evidence
                .iter()
                .zip(&word_specificity)
                .zip(&wanted_words)
                .filter_map(|((e, s), wanted)| e[i].weighted(WORD_WEIGHT * wanted.weight * s))
                .collect();
            let score = combined(&tags) + combined(&words);
            (score >= MIN_SCORE).then(|| (score, candidate.suggestion(tags, words)))
        })
        .collect();

    scored.sort_by(|(a, x), (b, y)| {
        b.total_cmp(a)
            .then_with(|| x.name.to_lowercase().cmp(&y.name.to_lowercase()))
            .then_with(|| i64::from(x.id).cmp(&i64::from(y.id)))
    });
    let best = scored.first().map_or(0.0, |(score, _)| *score);
    scored
        .into_iter()
        .take_while(|(score, _)| *score >= best * MIN_SHARE_OF_BEST)
        .take(MAX_SUGGESTIONS)
        .map(|(_, suggestion)| suggestion)
        .collect()
}

struct WantedWord {
    word: Word,
    weight: f64,
}

fn wanted_tags(profile: &AssetProfile) -> Vec<String> {
    let mut seen = HashSet::new();
    profile
        .tags
        .iter()
        .map(TagName::normalized)
        .filter(|tag| seen.insert(tag.clone()))
        .collect()
}

fn wanted_words(profile: &AssetProfile) -> Vec<WantedWord> {
    let description = profile.description.as_ref().map_or("", |d| d.as_str());
    let mut seen = HashSet::new();
    words::of(&profile.name)
        .chain(profile.tags.iter().flat_map(|tag| words::of(tag.as_str())))
        .map(|word| WantedWord { word, weight: 1.0 })
        .chain(words::of(description).map(|word| WantedWord {
            word,
            weight: DESCRIPTION_WORD,
        }))
        .filter(|wanted| seen.insert(wanted.word.stem.clone()))
        .collect()
}

struct Described<'a> {
    source: &'a AssetWithTags,
    tags: Vec<String>,
    named: HashSet<String>,
    described: HashSet<String>,
}

impl<'a> Described<'a> {
    fn new(source: &'a AssetWithTags) -> Self {
        let stems = |text: &str| words::of(text).map(|w| w.stem).collect::<HashSet<_>>();
        let mut named = stems(&source.asset.name);
        for tag in &source.tags {
            named.extend(stems(tag.name.as_str()));
        }
        let description = source.asset.description.as_ref();
        Self {
            source,
            tags: source.tags.iter().map(|t| t.name.normalized()).collect(),
            named,
            described: stems(description.map_or("", |d| d.as_str())),
        }
    }

    fn tag_label(&self, normalized: &str) -> Option<String> {
        let index = self.tags.iter().position(|tag| tag == normalized)?;
        Some(self.source.tags[index].name.as_str().to_string())
    }
}

struct Candidate<'a> {
    container: Described<'a>,
    contents: Vec<Described<'a>>,
}

fn candidates(subject: Option<AssetId>, assets: &[AssetWithTags]) -> Vec<Candidate<'_>> {
    let mut assets: Vec<&AssetWithTags> = assets.iter().collect();
    assets.sort_by_key(|a| i64::from(a.asset.id));

    let mut excluded: HashSet<i64> = subject.map(i64::from).into_iter().collect();
    loop {
        let before = excluded.len();
        for a in &assets {
            if a.asset.parent.is_some_and(|p| excluded.contains(&p.into())) {
                excluded.insert(a.asset.id.into());
            }
        }
        if excluded.len() == before {
            break;
        }
    }
    assets.retain(|a| !excluded.contains(&a.asset.id.into()));

    assets
        .iter()
        .filter(|a| a.asset.is_container)
        .map(|container| Candidate {
            container: Described::new(container),
            contents: assets
                .iter()
                .filter(|a| a.asset.parent == Some(container.asset.id))
                .map(|a| Described::new(a))
                .collect(),
        })
        .collect()
}

impl Candidate<'_> {
    fn has_tag(&self, tag: &str) -> bool {
        std::iter::once(&self.container)
            .chain(&self.contents)
            .any(|a| a.tags.iter().any(|t| t == tag))
    }

    fn tag_evidence(&self, tag: &str) -> Evidence {
        let labels: Vec<String> = self
            .contents
            .iter()
            .filter_map(|a| a.tag_label(tag))
            .collect();
        let own = self.container.tag_label(tag);
        let count = labels.len();
        let strength = either(
            if own.is_some() { OWN_TAG } else { 0.0 },
            self.held(count as f64),
        );
        let reason = match labels.into_iter().next() {
            Some(tag) => Some(LocationReason::HoldsTagged { tag, count }),
            None => own.map(|tag| LocationReason::Tagged { tag }),
        };
        Evidence { strength, reason }
    }

    fn word_evidence(&self, word: &Word) -> Evidence {
        let text = || word.text.clone();
        let (own, own_reason) = if self.container.named.contains(&word.stem) {
            (OWN_NAME, Some(LocationReason::NameMatches { word: text() }))
        } else if self.container.described.contains(&word.stem) {
            let reason = LocationReason::DescriptionMatches { word: text() };
            (OWN_DESCRIPTION, Some(reason))
        } else {
            (0.0, None)
        };

        let mut amount = 0.0;
        let mut matching = Vec::new();
        for asset in &self.contents {
            if asset.named.contains(&word.stem) {
                amount += 1.0;
            } else if !asset.source.asset.is_container && asset.described.contains(&word.stem) {
                amount += DESCRIPTION_WORD;
            } else {
                continue;
            }
            matching.push(asset);
        }
        let held_reason = match matching.as_slice() {
            [] => None,
            [only] => Some(LocationReason::Holds {
                name: only.source.asset.name.as_str().to_string(),
            }),
            many => Some(LocationReason::HoldsMatching {
                word: text(),
                count: many.len(),
            }),
        };
        Evidence {
            strength: either(own, self.held(amount)),
            reason: own_reason.or(held_reason),
        }
    }

    /// Grows with both the number of matching contents and their share, so neither a single
    /// match in a crowded container nor sheer size counts for much.
    fn held(&self, matching: f64) -> f64 {
        if matching == 0.0 {
            return 0.0;
        }
        matching / (matching + 1.0) * (matching / self.contents.len() as f64).sqrt()
    }

    fn suggestion(&self, tags: Vec<Match>, words: Vec<Match>) -> LocationSuggestion {
        let mut matches: Vec<Match> = tags.into_iter().chain(words).collect();
        matches.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut reasons = Vec::new();
        for Match { reason, .. } in matches {
            if !reasons.contains(&reason) {
                reasons.push(reason);
            }
        }
        reasons.truncate(MAX_REASONS);
        LocationSuggestion {
            id: self.container.source.asset.id,
            name: self.container.source.asset.name.clone(),
            reasons,
        }
    }
}

#[derive(Default)]
struct Evidence {
    strength: f64,
    reason: Option<LocationReason>,
}

struct Match {
    score: f64,
    reason: LocationReason,
}

impl Evidence {
    fn weighted(&self, weight: f64) -> Option<Match> {
        let reason = self.reason.clone()?;
        Some(Match {
            score: self.strength * weight,
            reason,
        })
    }
}

fn either(a: f64, b: f64) -> f64 {
    1.0 - (1.0 - a) * (1.0 - b)
}

/// 1 for something found in a single container, falling towards 0 as it is found everywhere.
fn specificity(evidence: &[Evidence]) -> f64 {
    let spread: f64 = evidence.iter().map(|e| e.strength).sum();
    let all = evidence.len() as f64 + 1.0;
    ((all / spread.max(1.0)).ln() / all.ln()).powi(2)
}

/// Halves each further match, so many weak ones can't outweigh a strong one.
fn combined(matches: &[Match]) -> f64 {
    let mut scores: Vec<f64> = matches.iter().map(|m| m.score).collect();
    scores.sort_by(f64::total_cmp);
    scores.iter().fold(0.0, |rest, score| score + rest / 2.0)
}
