//! The arithmetic behind search and recommendations, kept apart from the
//! queries so it can be tested without a database.

use std::collections::HashMap;

use pgvector::HalfVector;
use uuid::Uuid;

use crate::models::post::{Post, PostKind};

/// Reciprocal rank fusion: merges rankings (keyword hits, nearest vectors)
/// into one, by each item's rank in each list rather than their scores,
/// which aren't comparable. Something near the top of both lists beats
/// something first in only one. Ties keep the earlier list's order.
pub fn fuse(rankings: &[Vec<Uuid>], limit: usize) -> Vec<Uuid> {
    // The usual constant: dampens the gap between the very top ranks.
    const K: f64 = 60.0;

    let mut scores: HashMap<Uuid, (f64, usize)> = HashMap::new();
    let mut seen = 0;
    for ranking in rankings {
        for (rank, id) in ranking.iter().enumerate() {
            let entry = scores.entry(*id).or_insert_with(|| {
                seen += 1;
                (0.0, seen)
            });
            entry.0 += 1.0 / (K + rank as f64 + 1.0);
        }
    }
    let mut fused: Vec<(Uuid, f64, usize)> = scores.into_iter().map(|(id, (score, first))| (id, score, first)).collect();
    fused.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)));
    fused.into_iter().take(limit).map(|(id, ..)| id).collect()
}

/// Which vector-search hits (nearest first, with distances) count as
/// matches. Distances alone don't say: the nearest post is always nearest,
/// even to gibberish, and how far a good match sits depends on the query
/// (a short one sits further from everything). So a search has matches only
/// if its best hit is within `best_within`, and then only the hits about as
/// close as that best one, within `margin` of it.
pub fn matches(hits: &[(Uuid, f64)], best_within: f64, margin: f64) -> Vec<Uuid> {
    let Some(&(_, best)) = hits.first() else {
        return Vec::new();
    };
    if best > best_within {
        return Vec::new();
    }
    hits.iter().take_while(|(_, d)| *d <= best + margin).map(|(id, _)| *id).collect()
}

/// `weight` of `a` plus the rest of `b`, as a unit vector: a person's
/// profile mixed with what they actually click on.
pub fn blend(a: &HalfVector, b: &HalfVector, weight: f32) -> HalfVector {
    let mixed: Vec<f32> = a
        .to_vec()
        .iter()
        .zip(b.to_vec())
        .map(|(x, y)| weight * x.to_f32() + (1.0 - weight) * y.to_f32())
        .collect();
    let norm = mixed.iter().map(|x| x * x).sum::<f32>().sqrt();
    let unit: Vec<f32> = if norm == 0.0 { mixed } else { mixed.iter().map(|x| x / norm).collect() };
    HalfVector::from_f32_slice(&unit)
}

/// Moves posts of `kinds` ahead of the rest, each group keeping its order:
/// how the kinds someone picked at sign-up rank their feed before there's a
/// vector to rank it by.
pub fn kinds_first(posts: &mut [Post], kinds: &[PostKind]) {
    posts.sort_by_key(|post| !kinds.contains(&post.kind));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    #[test]
    fn agreement_beats_one_top_spot() {
        // 2 is second in both lists; 1 and 3 each top only one.
        let keyword = vec![id(1), id(2)];
        let semantic = vec![id(3), id(2)];
        assert_eq!(fuse(&[keyword, semantic], 10), [id(2), id(1), id(3)]);
    }

    #[test]
    fn one_list_keeps_its_order_and_limit() {
        assert_eq!(fuse(&[vec![id(3), id(1), id(2)], vec![]], 2), [id(3), id(1)]);
        assert!(fuse(&[], 5).is_empty());
    }

    #[test]
    fn matches_need_a_close_best_and_stay_near_it() {
        let hits = [(id(1), 0.55), (id(2), 0.60), (id(3), 0.70)];
        assert_eq!(matches(&hits, 0.72, 0.06), [id(1), id(2)]);
        assert!(matches(&[(id(1), 0.74), (id(2), 0.75)], 0.72, 0.06).is_empty());
        assert!(matches(&[], 0.72, 0.06).is_empty());
    }

    #[test]
    fn picked_kinds_go_first_in_order() {
        use crate::models::{post::PostStatus, user::PublicUser};

        let post = |n, kind| Post {
            id: id(n),
            author: PublicUser { id: id(100), username: None, avatar_url: None },
            kind,
            status: PostStatus::Open,
            title: String::new(),
            body: String::new(),
            looking_for: vec![],
            image_url: None,
            like_count: 0,
            comment_count: 0,
            liked: false,
            mine: false,
            board: None,
            created_at: chrono::DateTime::UNIX_EPOCH,
            updated_at: chrono::DateTime::UNIX_EPOCH,
        };
        let mut posts = [post(1, PostKind::Game), post(2, PostKind::Music), post(3, PostKind::Art), post(4, PostKind::Music)];
        kinds_first(&mut posts, &[PostKind::Music, PostKind::Art]);
        let ids: Vec<Uuid> = posts.iter().map(|post| post.id).collect();
        assert_eq!(ids, [id(2), id(3), id(4), id(1)]);

        kinds_first(&mut posts, &[]);
        assert_eq!(posts.iter().map(|post| post.id).collect::<Vec<_>>(), ids);
    }

    #[test]
    fn blends_to_a_unit_vector() {
        let a = HalfVector::from_f32_slice(&[1.0, 0.0]);
        let b = HalfVector::from_f32_slice(&[0.0, 1.0]);
        let mixed: Vec<f32> = blend(&a, &b, 0.5).to_vec().iter().map(|x| x.to_f32()).collect();
        let half = std::f32::consts::FRAC_1_SQRT_2;
        assert!((mixed[0] - half).abs() < 1e-3 && (mixed[1] - half).abs() < 1e-3, "{mixed:?}");
    }
}
