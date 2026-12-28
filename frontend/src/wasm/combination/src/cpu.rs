use wasm_bindgen::prelude::*;
use js_sys::Function;
// use web_sys::js_sys::Function;

use crate::stats::{MaxStats, MinStats, Stats};
use crate::prepare::{build_pan_data, prepare_items, BuildResult, MinItem, PanoplyIn, Requirement};

// pub mod stats;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
// use smallvec::SmallVec;

#[wasm_bindgen]
pub fn best_combo_cpu_impl(
    items_category_js: JsValue,
    weights_js: JsValue,
    min_js: JsValue,
    max_js: JsValue,
    pre_stats_js: JsValue,
    panoplies_js: JsValue,
    progress_cb: Option<Function>,
) -> Result<JsValue, JsValue> {
    // Deserialize input
    let items_category: Vec<Vec<MinItem>> = serde_wasm_bindgen::from_value(items_category_js)
        .map_err(|e| JsValue::from_str(&format!("deserialize categories: {e}")))?;
    let weights: Stats = serde_wasm_bindgen::from_value(weights_js)
        .map_err(|e| JsValue::from_str(&format!("deserialize weights: {e}")))?;
    let min_stats: MinStats = serde_wasm_bindgen::from_value(min_js)
        .map_err(|e| JsValue::from_str(&format!("deserialize min stats: {e}")))?;
    let max_stats: MaxStats = serde_wasm_bindgen::from_value(max_js)
        .map_err(|e| JsValue::from_str(&format!("deserialize max stats: {e}")))?;
    let pre_stats: Stats = serde_wasm_bindgen::from_value(pre_stats_js)
        .map_err(|e| JsValue::from_str(&format!("deserialize base stats: {e}")))?;
    let pans_in: Vec<PanoplyIn> = serde_wasm_bindgen::from_value(panoplies_js)
            .map_err(|e| JsValue::from_str(&format!("deserialize panoplies: {e}")))?;

    // log(format!("Rust starts calculating items in X categories: {:?}", items_category.len()));

    // let min_adj = &min_stats - &pre_stats;
    // let max_adj = &max_stats - &pre_stats;

    // log(format!("min_stats: {:?}", min_stats));

    // Expect Vec<Vec<MinItem>>: items_category[i] = list of items in that category
    // let categories: Vec<Vec<MinItem>> = serde_wasm_bindgen::from_value(items_category_js)
    //     .map_err(|e| JsValue::from_str(&format!("deserialize: {e}")))?;

    // Precompute panoply data & annotate items
    let pan = build_pan_data(&pans_in);
    let items = prepare_items(items_category, &pan);
    // let items = prepare_items(items_category, &pan, &pre_stats);

    // for category in &mut items {
    //     for item in category {
    //         if let Some(req) = &mut item.requirement {
    //             req.adjust_for_pre_stats(&pre_stats);
    //         }
    //     }
    // }
    // log(format!("panoplies: {:?}", pan));
    // log(format!("items: {:?}", items));

    // Hardcoded Malédiction de Cire Momore
    const PANO_CIRE_MOMORE_ID: &str = "6h";
    let pano_cire_momore_pid = pan.panoply_to_pid.get(PANO_CIRE_MOMORE_ID).copied();

    // if items.is_empty() {
    //     let empty = BestResult { value: 0.0, names: vec![] };
    //     return serde_wasm_bindgen::to_value(&empty).map_err(|e| JsValue::from_str(&format!("{e}")));
    // }
    for (category_i, item) in items.iter().enumerate() {
        if item.is_empty() {
            return Err(JsValue::from_str(&format!("category {category_i} is empty")));
        }
    }
    dbg!(items.len());

    let total_combinations: u128 = items.iter()
        .map(|slot_items| slot_items.len() as u128)
        .product();
    let target_updates = 50u128;
    let stride: u128 = (total_combinations / target_updates).clamp(100_000, 1_000_000);

    let mut combinations_done: u128 = 0;

    // Cartesian product
    let n = items.len();
    let mut idx = vec![0usize; n];
    let mut lowest_best_value = 0.0;
    // let mut best_idx = idx.clone();
    let mut heap: BinaryHeap<Reverse<BuildResult>> = BinaryHeap::new();

    if n == 0 {
        return Err(JsValue::from_str("no categories"));
    }
    let last = n - 1;
    let mut pcount = vec![0u8; pan.bonus.len()];
    let mut active: Vec<usize> = Vec::with_capacity(16); // panoplies with 2+ pieces
    let mut reqs: Vec<&Requirement> = Vec::with_capacity(n); // all but the panoply one
    let mut restricted = 0u32; // items needing at most one panoply
    let mut prefix = vec![pre_stats.clone(); n]; // prefix[d] = stats before slot d
    let mut build_stats = pre_stats.clone();
    let mut changed = 0; // first slot to (re)apply

    'search: loop {
        for d in changed..n {
            let item = &items[d][idx[d]];
            for &(pid, c) in &item.pan_sparse {
                let old = pcount[pid];
                pcount[pid] = old + c;
                if old < 2 && old + c >= 2 { active.push(pid); }
            }
            match &item.requirement {
                Some(Requirement::PanopliesBonusLessThan { .. }) => restricted += 1,
                Some(req) => reqs.push(req),
                None => {}
            }
            if d < last {
                let (lo, hi) = prefix.split_at_mut(d + 1);
                hi[0].clone_from(&lo[d]);
                hi[0] += &item.stats;
            }
        }

        let mut skip_build = restricted > 0 && active.len() > 1;
        if !skip_build {
            build_stats.clone_from(&prefix[last]);
            build_stats += &items[last][idx[last]].stats;
            for &pid in &active {
                build_stats += &pan.bonus[pid][pcount[pid] as usize - 1];
            }

            if let Some(pid) = pano_cire_momore_pid {
                let cap = match pcount[pid] {
                    0 | 1 => f32::INFINITY,
                    2 => 4.0,
                    3..=5 => 3.0,
                    _ => 2.0,
                };
                if build_stats.mp > cap { build_stats.mp = cap; }
                if build_stats.range > cap { build_stats.range = cap; }
                if build_stats.summon > cap { build_stats.summon = cap; }
            }

            for &req in &reqs {
                match req {
                    Requirement::PanopliesBonusLessThan { .. } => {}
                    // Requirement::PanopliesBonusLessThan { value } => {
                    //     if active_panoplies > 1 {
                    //         skip_build = true;
                    //         break;
                    //     }
                    // }
                    Requirement::ApLessThan { value } => {
                        if build_stats.ap >= *value {
                            build_stats.ap = *value - 1.0;
                        }
                    }
                    Requirement::MpLessThan { value } => {
                        if build_stats.mp >= *value {
                            build_stats.mp = *value - 1.0;
                        }
                    }
                    Requirement::ApLessThanAndMpLessThan { value, value_2 } => {
                        if build_stats.ap >= *value {
                            build_stats.ap = *value - 1.0;
                        }
                        if build_stats.mp >= *value_2 {
                            build_stats.mp = *value_2 - 1.0;
                        }
                    }
                    Requirement::ApLessThanOrMpLessThan { value, value_2 } => {
                        if build_stats.ap < *value
                            || build_stats.mp < *value_2
                            || max_stats.ap < *value
                            || max_stats.mp < *value_2
                        {
                            // if either one of the stat is already capped no need to do anything
                        } else if min_stats.ap >= *value && min_stats.mp >= *value_2 {
                            skip_build = true;
                            break;
                        } else if min_stats.ap >= *value {
                            build_stats.mp = *value_2 - 1.0;
                        } else if min_stats.mp >= *value_2 {
                            build_stats.ap = *value - 1.0;
                        } else if weights.ap > weights.mp {
                            build_stats.mp = *value_2 - 1.0;
                        } else {
                            build_stats.ap = *value - 1.0; // default to cap ap if equal weights
                        }
                    }
                }
            }
        }
        let build_value = if skip_build {
            0.0
        } else {
            build_stats.value(&weights, &min_stats, &max_stats)
        };

        if !skip_build && (heap.len() < 500 || build_value > lowest_best_value) {
        // if heap.len() < 500 || build_value > lowest_best_value {
            let ids_resp: Vec<String> = idx
                .iter()
                .enumerate()
                .map(|(ci, &ii)| items[ci][ii].id.clone())
                .collect();

            let build = BuildResult { value: build_value, ids: ids_resp };

            if heap.len() == 500 {
                heap.pop(); // drop the smallest
            }
            heap.push(Reverse(build));
            lowest_best_value = heap.peek().unwrap().0.value;
        }

        combinations_done += 1;
        if let Some(callback) = &progress_cb {
            if combinations_done % stride == 0 || combinations_done == total_combinations {
                // let progress = (combinations_done as f64) / (total_combinations as f64);
                // Ignore errors if the callback throws
                let _ = callback.call1(&JsValue::NULL, &JsValue::from_f64(combinations_done as f64));
            }
        }

        let mut k = last;
        loop {
            let item = &items[k][idx[k]];
            for &(pid, c) in item.pan_sparse.iter().rev() {
                let old = pcount[pid];
                pcount[pid] = old - c;
                if old >= 2 && old - c < 2 { active.pop(); }
            }
            match &item.requirement {
                Some(Requirement::PanopliesBonusLessThan { .. }) => restricted -= 1,
                Some(_) => { reqs.pop(); }
                None => {}
            }
            idx[k] += 1;
            if idx[k] < items[k].len() { break; }
            idx[k] = 0;
            if k == 0 { break 'search; }
            k -= 1;
        }
        changed = k;
    }

    // let names: Vec<String> = best_idx
    //     .iter()
    //     .enumerate()
    //     .map(|(ci, &ii)| items[ci][ii].name.clone())
    //     .collect();

    let mut results: Vec<BuildResult> = heap.into_iter().map(|r| r.0).collect();
    results.sort_by(|a, b| b.value.partial_cmp(&a.value).unwrap());

    serde_wasm_bindgen::to_value(&results)
    .map_err(|e| JsValue::from_str(&format!("serialize: {e}")))

    // let res = BestResult { value: best_value, names };
    // serde_wasm_bindgen::to_value(&res)
    //     .map_err(|e| JsValue::from_str(&format!("serialize: {e}")))
}
