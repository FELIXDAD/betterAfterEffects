//! BTreeMap against a sorted list, with every way of changing it.
use super::Rng;
use std::collections::BTreeMap;
use std::fmt::Debug;
use std::rc::Rc;

/// A value that knows how many of it there are.
#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct Counted(pub u32, Rc<()>);
impl PartialEq for Counted { fn eq(&self, o: &Self) -> bool { self.0 == o.0 } }

pub fn all(r: &mut Rng) {
    run("u8, ()", r, |n| n as u8, |_| ());
    run("u32, String", r, |n| n, |n| format!("value {n} that is long enough for the heap"));
    run("String, [u64; 5]", r, |n| format!("{n:05}"), |n| [u64::from(n); 5]);
    run("[u8; 3], u16", r, |n| [(n >> 16) as u8, (n >> 8) as u8, n as u8], |n| n as u16);
    run("u64, u128", r, |n| u64::from(n), |n| u128::from(n) << 64 | 5);
    run("(u32, String), Box", r, |n| (n / 3, n.to_string()), |n| Box::new(n));
    run("i16, bool", r, |n| n as i16, |n| n % 2 == 0);
    let one = Rc::new(());
    run("u32, counted", r, |n| n, |n| Counted(n, one.clone()));
    assert_eq!(Rc::strong_count(&one), 1, "every value dropped once");
}

fn run<K: Ord + Clone + Debug, V: PartialEq + Clone + Debug>(name: &str, r: &mut Rng, key: impl Fn(u32) -> K, val: impl Fn(u32) -> V) {
    let mut ops = 0u64;
    for round in 0..160u64 {
        let keys = [12u64, 40, 160, 900, 6000][(round % 5) as usize];
        // Mostly growing, mostly shrinking, or both alike.
        let grow = [80, 50, 25][(round / 5 % 3) as usize];
        let mut m: BTreeMap<K, V> = BTreeMap::new();
        let mut l: Vec<(K, V)> = Vec::new();
        for step in 0..3000u64 {
            ops += 1;
            let k = key(match round % 4 { 0 => (step % keys) as u32, 1 => (keys - step % keys) as u32, _ => r.below(keys) as u32 });
            let v = val(r.below(1000) as u32);
            let at = l.binary_search_by(|x| x.0.cmp(&k));
            if r.below(100) < grow {
                match r.below(3) {
                    0 => { let w = m.entry(k.clone()).or_insert_with(|| v.clone()); if let Ok(i) = at { assert_eq!(*w, l[i].1); } if let Err(i) = at { l.insert(i, (k, v)); } }
                    _ => { let old = m.insert(k.clone(), v.clone()); match at { Ok(i) => assert_eq!(old, Some(std::mem::replace(&mut l[i].1, v))), Err(i) => { assert_eq!(old, None); l.insert(i, (k, v)) } } }
                }
            } else {
                match r.below(6) {
                    0 => assert_eq!(m.pop_first(), if l.is_empty() { None } else { Some(l.remove(0)) }),
                    1 => assert_eq!(m.pop_last(), l.pop()),
                    2 => { let e = m.first_entry().map(|e| e.remove_entry()); assert_eq!(e, if l.is_empty() { None } else { Some(l.remove(0)) }) }
                    _ => assert_eq!(m.remove_entry(&k), at.ok().map(|i| l.remove(i))),
                }
            }
            assert_eq!(m.len(), l.len());
            if step % 97 == 0 { same(&m, &l); }
            if step % 701 == 700 {
                match r.below(6) {
                    0 => { let b = m.split_off(&key(r.below(keys) as u32)); let mut rest = l.split_off(l.len() - b.len()); same(&b, &rest); same(&m, &l); m.append(&mut b.clone()); l.append(&mut rest); }
                    1 => { let mut n = 0; m.retain(|_, _| { n += 1; n % 3 != 0 }); n = 0; l.retain(|_| { n += 1; n % 3 != 0 }); }
                    2 => { m = m.clone(); }
                    3 => { m = m.into_iter().collect(); }
                    4 => { let (mut a, mut b) = (0, 0); let x: Vec<_> = m.extract_if(.., |_, _| { a += 1; a % 2 == 0 }).collect(); let y: Vec<_> = l.extract_if(.., |_| { b += 1; b % 2 == 0 }).collect(); assert_eq!(x, y); }
                    _ => { let (lo, hi) = (key(r.below(keys / 2 + 1) as u32), key((keys / 2 + r.below(keys / 2 + 1)) as u32)); if lo <= hi { assert!(m.range(lo.clone()..hi.clone()).eq(l.iter().filter(|x| x.0 >= lo && x.0 < hi).map(|x| (&x.0, &x.1)))); } }
                }
                same(&m, &l);
            }
        }
        same(&m, &l);
        if round % 2 == 0 { while let Some((k, _)) = l.pop() { assert!(m.remove(&k).is_some()); } assert!(m.is_empty()); }
    }
    println!("BTreeMap<{name}>: {ops} ops ok");
}

fn same<K: Ord + Debug, V: PartialEq + Debug>(m: &BTreeMap<K, V>, l: &[(K, V)]) {
    assert!(m.iter().eq(l.iter().map(|x| (&x.0, &x.1))), "forwards");
    assert!(m.iter().rev().eq(l.iter().rev().map(|x| (&x.0, &x.1))), "backwards");
    for x in l.iter().step_by(7) { assert_eq!(m.get(&x.0), Some(&x.1)); }
}
