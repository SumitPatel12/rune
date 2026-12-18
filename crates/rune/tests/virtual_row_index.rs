use rune::{Cx, El, Env, GrowthSpec, Runtime, ScrollSpec, col, el};
use std::cell::Cell;
fn visible<S: 'static>(rt: &Runtime<S>) -> Vec<(String, [f32; 4])> {
    rt.elements()
        .into_iter()
        .filter(|e| e.visible[3] > 0.0)
        .filter_map(|e| {
            Some((
                e.path
                    .strip_prefix("#0/scroll/rows/")
                    .filter(|k| !k.contains('/'))?
                    .to_owned(),
                e.rect,
            ))
        })
        .collect()
}
fn until_idle<S: 'static>(rt: &mut Runtime<S>) -> usize {
    let mut frames = 0;
    while rt.frame(1.0 / 120.0) {
        frames += 1;
        assert!(frames < 60, "never rests");
    }
    frames
}
#[test]
fn a_row_index_keys_the_rows_near_the_viewport_and_lays_out_as_every_key_does() {
    thread_local! { static KEYS: Cell<usize> = const { Cell::new(0) }; }
    // (version, first id, count, keyed on demand)
    type S = (u32, usize, usize, bool);
    fn view(s: &S, _: &mut Cx<S>) -> El {
        let rows = col()
            .key("rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                s.2,
                20.0,
                |s: &S, i| {
                    if s.3 {
                        KEYS.set(KEYS.get() + 1)
                    }
                    format!("r{}", s.1 + i).into()
                },
                |s: &S, i| {
                    el().w_full()
                        .h(if (s.1 + i) % 100 == 7 { 50.0 } else { 20.0 })
                },
            )
            .virtual_rows_version(s.0);
        let rows = if s.3 {
            rows.virtual_row_index(|s: &S, key| {
                key.strip_prefix('r')?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(s.1)
                    .filter(|&i| i < s.2)
            })
        } else {
            rows
        };
        col().w_full().h_full().child(
            col()
                .key("scroll")
                .w_full()
                .grow(1.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows),
        )
    }
    let list = |lazy| {
        let mut rt = Runtime::new(
            (0, 1000, 200_000, lazy),
            view,
            (300.0, 400.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        until_idle(&mut rt);
        rt
    };
    let (mut a, mut b) = (list(false), list(true));
    let same = |a: &Runtime<S>, b: &Runtime<S>, step: &str| {
        let (va, vb) = (visible(a), visible(b));
        assert!(!va.is_empty(), "{step}");
        assert_eq!(va, vb, "{step}");
    };
    same(&a, &b, "first showing");
    assert!(
        KEYS.get() < 400,
        "the first showing asked for {} keys",
        KEYS.get()
    );

    KEYS.set(0);
    for step in 0..40 {
        for rt in [&mut a, &mut b] {
            rt.wheel(150.0, 200.0, if step < 30 { -230.0 } else { 90.0 });
            rt.frame(1.0 / 120.0);
        }
        same(&a, &b, &format!("wheel {step}"));
    }
    assert!(KEYS.get() < 1500, "scrolling asked for {} keys", KEYS.get());

    KEYS.set(0);
    for rt in [&mut a, &mut b] {
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_into_view("r151000")
        });
        rt.frame(1.0 / 120.0);
        until_idle(rt);
    }
    same(&a, &b, "a far row revealed by key");
    assert!(visible(&b).iter().any(|(k, _)| k == "r151000"));
    assert!(
        KEYS.get() < 800,
        "revealing a far row asked for {} keys",
        KEYS.get()
    );

    // A page lands above: the reader's rows stay where they are, and a row measured off the
    // estimate keeps its height at its new index.
    KEYS.set(0);
    let before = visible(&b);
    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 = 1;
            s.1 = 500;
            s.2 = 200_500;
        });
        until_idle(rt);
    }
    same(&a, &b, "a page prepended");
    assert_eq!(visible(&b), before, "the reader's rows stay in place");
    assert!(
        KEYS.get() < 800,
        "a new version asked for {} keys",
        KEYS.get()
    );

    // A one-row append takes the recycled buffer path and preserves the viewport.
    KEYS.set(0);
    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 += 1;
            s.2 += 1;
        });
        until_idle(rt);
    }
    same(&a, &b, "one row appended");
    assert_eq!(visible(&b), before);
    assert!(KEYS.get() < 800);

    // Rows removed above and below the reader, the tall row among them.
    KEYS.set(0);
    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 = 3;
            s.1 = 1100;
            s.2 = 160_000;
        });
        until_idle(rt);
    }
    same(&a, &b, "rows removed");
    assert!(
        KEYS.get() < 800,
        "removing rows asked for {} keys",
        KEYS.get()
    );

    // Everything the reader saw goes: both lists show the rows left from the same place.
    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 = 4;
            s.2 = 100;
        });
        until_idle(rt);
    }
    same(&a, &b, "the rows in view removed");
}

#[test]
fn rows_keyed_on_demand_rename_a_duplicate_key_they_meet() {
    fn view(_: &(), _: &mut Cx<()>) -> El {
        col()
            .key("scroll")
            .size(200.0, 200.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(
                col()
                    .key("rows")
                    .w_full()
                    .growth(GrowthSpec::default())
                    .virtual_rows(3, 40.0, |_: &(), _| "dup".into(), |_: &(), _| el().h(20.0))
                    .virtual_rows_version(0u32)
                    .virtual_row_index(|_: &(), key| (key == "dup").then_some(0)),
            )
    }
    let mut rt = Runtime::new((), view, (200.0, 200.0), Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(1.0);
    let keys: Vec<_> = rt
        .elements()
        .into_iter()
        .filter_map(|e| e.key)
        .filter(|k| k.starts_with("dup"))
        .collect();
    assert_eq!(keys, ["dup", "dup#dup1", "dup#dup2"]);
}

#[test]
fn an_unseen_row_supports_selection_and_keyed_offsets() {
    thread_local! { static DISTANT: Cell<usize> = const { Cell::new(0) }; }
    thread_local! { static BUILDS: Cell<usize> = const { Cell::new(0) }; }
    fn view(_: &(), _: &mut Cx<()>) -> El {
        let list = col()
            .key("rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                20_000,
                20.,
                |_: &(), i| format!("r{i}").into(),
                |_: &(), i| {
                    BUILDS.set(BUILDS.get() + 1);
                    if i == 19999 {
                        DISTANT.set(DISTANT.get() + 1);
                    }
                    rune::text(format!("item {i}")).selectable(true).h(20.)
                },
            )
            .virtual_rows_version(1)
            .virtual_row_index(|_: &(), key| key.strip_prefix('r')?.parse().ok());
        col().w_full().h_full().child(
            col()
                .key("scroll")
                .w_full()
                .grow(1.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(list),
        )
    }
    let mut rt = Runtime::new((), view, (300., 400.), Env::new(true, 1.));
    rt.frame(0.);
    until_idle(&mut rt);
    for selector in ["/r19999", "rows//r19999", "r19999/", ""] {
        BUILDS.set(0);
        rt.update(|_, tx| tx.select_all_text(selector));
        until_idle(&mut rt);
        assert_eq!(rt.selected_text(), None);
        assert!(BUILDS.get() < 200, "unbounded search for {selector:?}");
    }
    BUILDS.set(0);
    DISTANT.set(0);
    rt.update(|_, tx| tx.select_all_text("rows/r19999"));
    rt.frame(0.);
    assert_eq!(DISTANT.get(), 1, "reuse the search result when pinning");
    until_idle(&mut rt);
    assert_eq!(rt.selected_text().as_deref(), Some("item 19999"));
    assert!(BUILDS.get() < 200);
    rt.update(|_, tx| tx.select_all_text("r19000"));
    until_idle(&mut rt);
    assert_eq!(rt.selected_text().as_deref(), Some("item 19000"));
    rt.update(|_, tx| {
        tx.instant();
        tx.scroll_key_to("r12500", 0.);
    });
    until_idle(&mut rt);
    assert!(visible(&rt).iter().any(|(key, _)| key == "r12500"));
}
mod indexed_selection {
    use super::until_idle;
    use rune::{
        Cx, El, Env, GrowthSpec, Key, KeyEvent, Mods, Runtime, ScrollSpec, SelectionCopyBudget,
        SelectionCopyStep, col, text,
    };

    fn document(caret: bool) -> Runtime<bool> {
        fn view(caret: &bool, _: &mut Cx<bool>) -> El {
            let list = col()
                .key("rows")
                .w_full()
                .growth(GrowthSpec::default())
                .selection_group(!*caret)
                .virtual_overscan(0., 0.)
                .virtual_rows(
                    100,
                    24.,
                    |_: &bool, i| format!("r{i}").into(),
                    |_: &bool, i| {
                        col()
                            .w_full()
                            .h(24.)
                            .child(text(format!("item {i}")).key("body").selectable(true))
                    },
                )
                .virtual_rows_version(1)
                .virtual_row_index(|_: &bool, key| key.strip_prefix('r')?.parse().ok());
            let doc = if *caret {
                col()
                    .key("doc")
                    .w_full()
                    .selection_group(true)
                    .caret_browsing(true)
                    .child(list)
            } else {
                list
            };
            col().w_full().h_full().child(
                col()
                    .key("scroll")
                    .size(280., 120.)
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(doc),
            )
        }
        let mut rt = Runtime::new(caret, view, (280., 140.), Env::new(true, 1.));
        rt.frame(0.);
        until_idle(&mut rt);
        rt
    }

    #[test]
    fn document_end_seeks_an_unvisited_row() {
        let mut rt = document(true);
        assert!(rt.find("r99").is_none());
        rt.key(KeyEvent {
            key: Key::Tab,
            mods: Mods::default(),
        });
        rt.frame(0.);
        let mac = cfg!(target_os = "macos");
        rt.key(KeyEvent {
            key: if mac { Key::Down } else { Key::End },
            mods: Mods {
                cmd: mac,
                ctrl: !mac,
                ..Mods::default()
            },
        });
        rt.frame(0.);
        assert!(rt.find("r99").is_some());
        rt.key(KeyEvent {
            key: Key::Left,
            mods: Mods {
                shift: true,
                ..Mods::default()
            },
        });
        rt.frame(0.);
        assert_eq!(rt.selected_text().as_deref(), Some("9"));
    }

    #[test]
    fn scrolling_to_an_unvisited_row_preserves_an_in_progress_copy() {
        let mut rt = document(false);
        rt.update(|_, tx| tx.select_all_text("rows"));
        until_idle(&mut rt);
        let mut job = rt.begin_selection_copy().expect("selection");
        let budget = SelectionCopyBudget::rows(10);
        assert!(matches!(
            rt.step_selection_copy(&mut job, budget),
            SelectionCopyStep::Pending(_)
        ));
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_key_to("r50", 0.);
        });
        until_idle(&mut rt);
        assert!(rt.find("r50").is_some());
        for _ in 0..12 {
            match rt.step_selection_copy(&mut job, budget) {
                SelectionCopyStep::Pending(_) => {}
                SelectionCopyStep::Invalidated(reason) => panic!("copy invalidated: {reason:?}"),
                SelectionCopyStep::Complete(result) => {
                    let expected = (0..100)
                        .map(|i| format!("item {i}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    assert_eq!(result.text(), expected);
                    return;
                }
            }
        }
        panic!("copy never finished");
    }
}
#[test]
fn row_estimates_place_unseen_rows_without_keying_them() {
    thread_local! {
        static KEYS: Cell<usize> = const { Cell::new(0) };
        static ESTIMATES: Cell<usize> = const { Cell::new(0) };
    }
    // (version, first id, count, keyed on demand, estimates)
    type S = (u32, usize, usize, bool, bool);
    // Every hundredth row is tall and estimated exactly; every 37th is estimated 10 short.
    fn height(id: usize) -> f32 {
        if id % 100 == 7 {
            50.0
        } else if id % 37 == 3 {
            40.0
        } else {
            20.0
        }
    }
    fn view(s: &S, _: &mut Cx<S>) -> El {
        let rows = col()
            .key("rows")
            .w_full()
            .growth(GrowthSpec::default())
            .virtual_rows(
                s.2,
                20.0,
                |s: &S, i| {
                    if s.3 {
                        KEYS.set(KEYS.get() + 1)
                    }
                    format!("r{}", s.1 + i).into()
                },
                |s: &S, i| el().w_full().h(height(s.1 + i)),
            )
            .virtual_rows_version(s.0);
        let rows = if s.4 {
            rows.virtual_row_estimates(|s: &S, i| {
                ESTIMATES.set(ESTIMATES.get() + 1);
                let id = s.1 + i;
                match height(id) {
                    h if h == 40.0 => Some(30.0),
                    h if h == 50.0 => Some(50.0),
                    _ => None,
                }
            })
            .virtual_row_estimates_version(s.0)
        } else {
            rows
        };
        let rows = if s.3 {
            rows.virtual_row_index(|s: &S, key| {
                key.strip_prefix('r')?
                    .parse::<usize>()
                    .ok()?
                    .checked_sub(s.1)
                    .filter(|&i| i < s.2)
            })
        } else {
            rows
        };
        col().w_full().h_full().child(
            col()
                .key("scroll")
                .w_full()
                .grow(1.0)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(rows),
        )
    }
    let list = |lazy, estimates| {
        let mut rt = Runtime::new(
            (0, 1000, 20_000, lazy, estimates),
            view,
            (300.0, 400.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        until_idle(&mut rt);
        rt
    };
    let offset = |rt: &Runtime<S>| rt.scroll_offset_f64("scroll").unwrap().1;
    let (mut a, mut b) = (list(false, true), list(true, true));
    let same = |a: &Runtime<S>, b: &Runtime<S>, step: &str| {
        let (va, vb) = (visible(a), visible(b));
        assert!(!va.is_empty(), "{step}");
        assert_eq!(va, vb, "{step}");
        assert_eq!(offset(a), offset(b), "{step}");
    };
    same(&a, &b, "first showing");
    assert!(KEYS.get() < 400, "the first showing asked for {} keys", KEYS.get());

    KEYS.set(0);
    for step in 0..40 {
        for rt in [&mut a, &mut b] {
            rt.wheel(150.0, 200.0, if step < 30 { -230.0 } else { 90.0 });
            rt.frame(1.0 / 120.0);
        }
        same(&a, &b, &format!("wheel {step}"));
    }
    assert!(KEYS.get() < 1500, "scrolling asked for {} keys", KEYS.get());

    // A far row lands where the estimates of the rows never built put it.
    KEYS.set(0);
    let mut plain = list(true, false);
    for rt in [&mut a, &mut b, &mut plain] {
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_key_to("r16000", 0.0)
        });
        rt.frame(1.0 / 120.0);
        until_idle(rt);
    }
    same(&a, &b, "a far row revealed by key");
    assert!(visible(&b).iter().any(|(k, _)| k == "r16000"));
    assert!(KEYS.get() < 1600, "revealing a far row asked for {} keys", KEYS.get());
    let tall = (1000..16000).filter(|id| id % 100 == 7).count() as f32;
    let short = (1000..16000).filter(|id| id % 100 != 7 && id % 37 == 3).count() as f32;
    let uniform = 15000.0 * 20.0;
    assert!((offset(&plain) as f32 - uniform).abs() < 2000.0, "{}", offset(&plain));
    let estimated = uniform + tall * 30.0 + short * 10.0;
    assert!(
        (offset(&b) as f32 - estimated).abs() < 2000.0,
        "the offset {} follows the estimates {estimated}",
        offset(&b)
    );

    // A new version re-reads the estimates and keeps the reader's rows in place.
    KEYS.set(0);
    let before = visible(&b);
    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 = 1;
            s.1 = 500;
            s.2 = 20_500;
        });
        until_idle(rt);
    }
    same(&a, &b, "a page prepended");
    assert_eq!(visible(&b), before, "the reader's rows stay in place");
    assert!(KEYS.get() < 800, "a new version asked for {} keys", KEYS.get());

    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 += 1;
            s.2 += 1;
        });
        until_idle(rt);
    }
    same(&a, &b, "one row appended");
    assert_eq!(visible(&b), before);

    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 = 3;
            s.1 = 1100;
            s.2 = 16_000;
        });
        until_idle(rt);
    }
    same(&a, &b, "rows removed");

    // Unchanged frames read no estimates.
    ESTIMATES.set(0);
    for step in 0..10 {
        for rt in [&mut a, &mut b] {
            rt.wheel(150.0, 200.0, -60.0);
            rt.frame(1.0 / 120.0);
        }
        same(&a, &b, &format!("wheel after {step}"));
    }
    assert_eq!(ESTIMATES.get(), 0, "scrolling re-read estimates");

    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 = 4;
            s.2 = 100;
        });
        until_idle(rt);
    }
    same(&a, &b, "the rows in view removed");

    // Dropping the estimates returns unseen rows to the uniform height.
    for rt in [&mut a, &mut b] {
        rt.update(|s, tx| {
            tx.instant();
            s.0 = 5;
            s.2 = 20_000;
            s.4 = false;
        });
        until_idle(rt);
        rt.update(|_, tx| {
            tx.instant();
            tx.scroll_key_to("r9000", 0.0)
        });
        rt.frame(1.0 / 120.0);
        until_idle(rt);
    }
    same(&a, &b, "estimates dropped");
}
