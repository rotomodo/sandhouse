//! The new space menu's order: for each board, the kinds of space it's most
//! likely to want, first (`order`, which the side panel's data carries, so
//! the menu opens without asking).
//!
//! Two things go into it (`models::space::order_kinds`):
//!
//! * **The board's own use**: its spaces of each kind, plus the days
//!   something in them changed (`space_activity`), recent ones counting
//!   more. Read live, so making a space moves its kind up at once. It soon
//!   counts for most of the order.
//! * **What boards like it use.** Boards have vectors of their name and
//!   description (the embedding worker makes them when either changes).
//!   Every night `rebuild` groups the vectors into clusters (k-means, on
//!   the first `DIMS` numbers, which this model makes a fair vector of
//!   their own), and keeps each cluster's average use of each kind. A
//!   board takes the mix of its `NEAREST` clusters, the nearest counting
//!   most: `place`, as soon as it's embedded, and again at each rebuild.
//!
//! Each board counts once in its cluster's average (its uses as shares
//! adding up to 1), and averages are evened out towards everyone's
//! (`PRIOR`), so no one board, big or alone in its cluster, shows through.
//! Until there are `MIN_BOARDS` boards with vectors there are no clusters,
//! and everyone's average stands in.

use std::collections::HashMap;

use pgvector::HalfVector;
use sqlx::{PgPool, types::Uuid};

use models::space::{SpaceKind, order_kinds};

use crate::{
    db::{
        self,
        space_order::{NewCluster, Place},
    },
    embed::MODEL_ID,
};

/// How many of a vector's numbers clustering uses.
pub const DIMS: usize = 256;
/// How many clusters a board takes its mix from.
pub const NEAREST: usize = 3;
/// How far back activity counts, and how fast it fades.
pub const ACTIVE_DAYS: i32 = 60;
pub const HALF_LIFE_DAYS: f64 = 30.0;
/// About this many boards per cluster, up to `MAX_CLUSTERS`.
const BOARDS_PER_CLUSTER: usize = 10;
const MAX_CLUSTERS: usize = 100;
/// Fewer boards than this, and there are no clusters.
pub const MIN_BOARDS: usize = 20;
/// How many boards' worth of everyone's average each cluster's is evened
/// out with.
const PRIOR: f32 = 5.0;
/// How sharply nearer clusters outweigh farther ones: weights go as
/// `exp(SHARPNESS * similarity)`.
const SHARPNESS: f32 = 20.0;
/// k-means stops after this many rounds, if it hasn't settled before.
const ROUNDS: usize = 30;

/// The kinds for `board`'s new space menu, most likely first.
pub async fn order(db: &PgPool, board: Uuid) -> sqlx::Result<Vec<SpaceKind>> {
    let own = db::space_order::usage(db, board, ACTIVE_DAYS, HALF_LIFE_DAYS).await?;
    let mut others = db::space_order::neighbour_shares(db, MODEL_ID, board).await?;
    if others.is_empty() {
        others = db::space_order::everyones_shares(db, MODEL_ID).await?;
    }
    Ok(order_kinds(&own, &others))
}

/// Puts newly embedded boards in their nearest clusters, if there are any
/// yet.
pub async fn place(db: &PgPool, boards: &[(Uuid, HalfVector)]) -> sqlx::Result<()> {
    let centroids = db::space_order::centroids(db, MODEL_ID).await?;
    if centroids.is_empty() || boards.is_empty() {
        return Ok(());
    }
    let places: Vec<Place> =
        boards.iter().map(|(board, vector)| place_of(*board, &centroids, &prefix(vector))).collect();
    db::space_order::set_places(db, MODEL_ID, &places).await
}

/// Groups every board's vector into clusters again, works out what each
/// cluster's boards use, and places every board: the nightly job. Returns
/// how many clusters it made.
pub async fn rebuild(db: &PgPool) -> sqlx::Result<usize> {
    let boards = db::space_order::board_vectors(db, MODEL_ID).await?;
    let usage = db::space_order::all_usage(db, ACTIVE_DAYS, HALF_LIFE_DAYS).await?;
    let shares: HashMap<Uuid, Vec<(SpaceKind, f32)>> =
        usage.into_iter().filter_map(|(board, used)| as_shares(&used).map(|shares| (board, shares))).collect();
    let everyone = average(shares.values().map(Vec::as_slice));

    let mut clusters =
        vec![NewCluster { number: 0, centroid: Vec::new(), boards: shares.len() as i32, shares: everyone.clone() }];
    let mut places = Vec::new();
    if boards.len() >= MIN_BOARDS {
        let points: Vec<Vec<f32>> = boards.iter().map(|(_, vector)| prefix(vector)).collect();
        let k = (boards.len() / BOARDS_PER_CLUSTER).clamp(2, MAX_CLUSTERS);
        // From last night's centres when there are as many, so clusters
        // keep their numbers and settle quickly.
        let previous: Vec<Vec<f32>> =
            db::space_order::centroids(db, MODEL_ID).await?.into_iter().map(|(_, centroid)| centroid).collect();
        let start =
            if previous.len() == k && previous.iter().all(|c| c.len() == DIMS) { previous } else { seeds(&points, k) };
        let (centres, assigned) = kmeans(&points, start);
        for (c, centre) in centres.iter().enumerate() {
            let members: Vec<&[(SpaceKind, f32)]> = boards
                .iter()
                .zip(&assigned)
                .filter(|(_, at)| **at == c)
                .filter_map(|((board, _), _)| shares.get(board).map(Vec::as_slice))
                .collect();
            clusters.push(NewCluster {
                number: c as i16 + 1,
                centroid: centre.clone(),
                boards: assigned.iter().filter(|at| **at == c).count() as i32,
                shares: evened(&members, &everyone),
            });
        }
        let numbered: Vec<(i16, Vec<f32>)> =
            centres.into_iter().enumerate().map(|(c, centre)| (c as i16 + 1, centre)).collect();
        places = boards.iter().zip(&points).map(|((board, _), point)| place_of(*board, &numbered, point)).collect();
    }
    db::space_order::replace_clusters(db, MODEL_ID, &clusters, &places).await?;
    Ok(clusters.len() - 1)
}

/// The first `DIMS` numbers, scaled to length 1.
pub fn prefix(vector: &HalfVector) -> Vec<f32> {
    unit(vector.as_slice().iter().take(DIMS).map(|x| x.to_f32()).collect())
}

fn unit(mut v: Vec<f32>) -> Vec<f32> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// The index of the centre nearest `point`.
fn closest(centres: &[Vec<f32>], point: &[f32]) -> usize {
    centres
        .iter()
        .enumerate()
        .map(|(i, centre)| (i, dot(centre, point)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(0, |(i, _)| i)
}

/// k-means on unit vectors, by cosine (each centre the average of its
/// points, scaled to length 1), from `start`: the centres, and which each
/// point is in. A centre left with no points stays where it was.
pub fn kmeans(points: &[Vec<f32>], start: Vec<Vec<f32>>) -> (Vec<Vec<f32>>, Vec<usize>) {
    let mut centres = start;
    let mut assigned = vec![usize::MAX; points.len()];
    let dims = points.first().map_or(0, Vec::len);
    for _ in 0..ROUNDS {
        let mut moved = false;
        for (point, at) in points.iter().zip(assigned.iter_mut()) {
            let nearest = closest(&centres, point);
            if *at != nearest {
                *at = nearest;
                moved = true;
            }
        }
        if !moved {
            break;
        }
        let mut sums = vec![vec![0.0f32; dims]; centres.len()];
        for (point, &at) in points.iter().zip(&assigned) {
            sums[at].iter_mut().zip(point).for_each(|(sum, x)| *sum += x);
        }
        for (centre, sum) in centres.iter_mut().zip(sums) {
            if sum.iter().any(|x| *x != 0.0) {
                *centre = unit(sum);
            }
        }
    }
    (centres, assigned)
}

/// `k` starting centres, spread out (k-means++): each next one picked with
/// odds growing with its distance from those picked so far. The same points
/// always give the same centres.
pub fn seeds(points: &[Vec<f32>], k: usize) -> Vec<Vec<f32>> {
    let mut random = Xorshift(0x9e37_79b9_7f4a_7c15);
    let mut centres = Vec::with_capacity(k);
    let Some(first) = points.get(random.below(points.len())) else {
        return centres;
    };
    centres.push(first.clone());
    // How far each point is from its nearest centre so far, squared.
    let mut far: Vec<f32> = points.iter().map(|p| (1.0 - dot(p, first)).max(0.0).powi(2)).collect();
    while centres.len() < k.min(points.len()) {
        let total: f32 = far.iter().sum();
        let pick = if total > 0.0 {
            let mut left = random.unit() * total;
            far.iter()
                .position(|d| {
                    left -= d;
                    left <= 0.0
                })
                .unwrap_or(points.len() - 1)
        } else {
            random.below(points.len())
        };
        let centre = points[pick].clone();
        for (d, p) in far.iter_mut().zip(points) {
            *d = d.min((1.0 - dot(p, &centre)).max(0.0).powi(2));
        }
        centres.push(centre);
    }
    centres
}

/// A board's `NEAREST` clusters, nearest first, weighted by how near.
fn place_of(board: Uuid, centres: &[(i16, Vec<f32>)], point: &[f32]) -> Place {
    let mut near: Vec<(i16, f32)> = centres.iter().map(|(number, centre)| (*number, dot(centre, point))).collect();
    near.sort_by(|a, b| b.1.total_cmp(&a.1));
    near.truncate(NEAREST);
    let best = near.first().map_or(0.0, |(_, similarity)| *similarity);
    let raw: Vec<f32> = near.iter().map(|(_, similarity)| (SHARPNESS * (similarity - best)).exp()).collect();
    let total: f32 = raw.iter().sum();
    Place {
        board,
        clusters: near.iter().map(|(number, _)| *number).collect(),
        weights: raw.iter().map(|w| w / total).collect(),
    }
}

/// A board's uses as shares adding up to 1; `None` if it uses nothing.
fn as_shares(used: &[(SpaceKind, f32)]) -> Option<Vec<(SpaceKind, f32)>> {
    let total: f32 = used.iter().map(|(_, n)| n.max(0.0)).sum();
    (total > 0.0).then(|| used.iter().map(|(kind, n)| (*kind, n.max(0.0) / total)).collect())
}

/// Each kind's average share over `boards`.
fn average<'a>(boards: impl Iterator<Item = &'a [(SpaceKind, f32)]>) -> Vec<(SpaceKind, f32)> {
    let mut sums: HashMap<SpaceKind, f32> = HashMap::new();
    let mut count = 0usize;
    for shares in boards {
        count += 1;
        for (kind, share) in shares {
            *sums.entry(*kind).or_default() += share;
        }
    }
    in_order(SpaceKind::ALL.iter().map(|kind| (*kind, sums.get(kind).copied().unwrap_or(0.0) / count.max(1) as f32)))
}

/// A cluster's average share per kind, evened out with `PRIOR` boards'
/// worth of `everyone`'s.
fn evened(members: &[&[(SpaceKind, f32)]], everyone: &[(SpaceKind, f32)]) -> Vec<(SpaceKind, f32)> {
    let n = members.len() as f32;
    let of = |shares: &[(SpaceKind, f32)], kind: SpaceKind| {
        shares.iter().filter(|(k, _)| *k == kind).map(|(_, s)| *s).sum::<f32>()
    };
    in_order(SpaceKind::ALL.iter().map(|&kind| {
        let sum: f32 = members.iter().map(|shares| of(shares, kind)).sum();
        (kind, (sum + PRIOR * of(everyone, kind)) / (n + PRIOR))
    }))
}

/// Without the kinds nobody uses.
fn in_order(shares: impl Iterator<Item = (SpaceKind, f32)>) -> Vec<(SpaceKind, f32)> {
    shares.filter(|(_, share)| *share > 0.0).collect()
}

/// A small, fixed random sequence, for `seeds`.
struct Xorshift(u64);

impl Xorshift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    /// In 0..n (n > 0).
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    /// In 0..1.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unit vector mostly along `axis`, nudged by `wobble`.
    fn near(axis: usize, wobble: f32) -> Vec<f32> {
        let mut v = vec![0.0; 8];
        v[axis] = 1.0;
        v[(axis + 1) % 8] = wobble;
        unit(v)
    }

    #[test]
    fn kmeans_finds_the_groups() {
        let points: Vec<Vec<f32>> =
            [0, 0, 0, 3, 3, 3, 6, 6].iter().enumerate().map(|(i, &axis)| near(axis, 0.05 * i as f32)).collect();
        let (centres, assigned) = kmeans(&points, seeds(&points, 3));
        assert_eq!(centres.len(), 3);
        assert!(assigned[0] == assigned[1] && assigned[1] == assigned[2]);
        assert!(assigned[3] == assigned[4] && assigned[4] == assigned[5]);
        assert_eq!(assigned[6], assigned[7]);
        let groups: std::collections::HashSet<usize> = [assigned[0], assigned[3], assigned[6]].into();
        assert_eq!(groups.len(), 3, "three different clusters");
        // The same points give the same seeds.
        assert_eq!(seeds(&points, 3), seeds(&points, 3));
    }

    #[test]
    fn a_board_leans_on_its_nearest_cluster() {
        let centres = vec![(1, near(0, 0.0)), (2, near(3, 0.0)), (3, near(6, 0.0)), (4, near(5, 0.0))];
        let place = place_of(Uuid::nil(), &centres, &near(0, 0.2));
        assert_eq!(place.clusters.len(), NEAREST);
        assert_eq!(place.clusters[0], 1);
        assert!(place.weights[0] > 0.9, "{:?}", place.weights);
        assert!((place.weights.iter().sum::<f32>() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_cluster_of_one_mostly_shows_everyones() {
        let everyone = vec![(SpaceKind::Pages, 0.5), (SpaceKind::Todo, 0.5)];
        let alone: &[(SpaceKind, f32)] = &[(SpaceKind::Latex, 1.0)];
        let shares = evened(&[alone], &everyone);
        let of = |kind| shares.iter().find(|(k, _)| *k == kind).map_or(0.0, |(_, s)| *s);
        assert!(of(SpaceKind::Latex) < of(SpaceKind::Pages));
        assert!((shares.iter().map(|(_, s)| s).sum::<f32>() - 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_big_board_counts_as_one() {
        let big = as_shares(&[(SpaceKind::Todo, 400.0)]).unwrap();
        let small = as_shares(&[(SpaceKind::Pages, 1.0)]).unwrap();
        let everyone = average([big.as_slice(), small.as_slice()].into_iter());
        assert_eq!(everyone, [(SpaceKind::Pages, 0.5), (SpaceKind::Todo, 0.5)]);
        assert_eq!(as_shares(&[]), None);
    }
}
