//! Channels of each kind: every message arrives once, in order per sender, and is dropped once.
use std::sync::Arc;
use std::sync::mpsc::*;
use std::time::Duration;

#[derive(Debug)]
struct Item(usize, usize, #[allow(dead_code)] Arc<()>, [u64; 9]);

pub fn all() {
    let one = Arc::new(());
    for cap in [None, Some(0), Some(1), Some(7)] {
        let (senders, each) = (4, 4000);
        let count = std::thread::scope(|s| {
            let (txs, rx): (Vec<Box<dyn Fn(Item) -> bool + Send>>, Receiver<Item>) = match cap {
                None => { let (tx, rx) = channel(); ((0..senders).map(|_| { let tx = tx.clone(); Box::new(move |i| tx.send(i).is_ok()) as _ }).collect(), rx) }
                Some(n) => { let (tx, rx) = sync_channel(n); ((0..senders).map(|_| { let tx = tx.clone(); Box::new(move |i| tx.send(i).is_ok()) as _ }).collect(), rx) }
            };
            for (n, tx) in txs.into_iter().enumerate() { let one = one.clone(); s.spawn(move || for i in 0..each { assert!(tx(Item(n, i, one.clone(), [i as u64; 9]))); }); }
            let mut next = vec![0; senders]; let mut count = 0;
            for i in rx { assert_eq!(i.1, next[i.0]); assert_eq!(i.3, [i.1 as u64; 9]); next[i.0] += 1; count += 1; }
            count
        });
        assert_eq!(count, senders * each);
        assert_eq!(Arc::strong_count(&one), 1, "each dropped once");
        // Messages nobody takes, a receiver that goes away, times that run out.
        let (tx, rx) = sync_channel(cap.unwrap_or(3));
        let item = |n| Item(n, 0, one.clone(), [0; 9]);
        let room = cap.unwrap_or(3);
        for n in 0..room { assert!(tx.try_send(item(n)).is_ok()); }
        match tx.try_send(item(99)) { Err(TrySendError::Full(i)) => assert_eq!(i.0, 99), x => panic!("{x:?}") }
        if room > 0 { assert_eq!(rx.recv_timeout(Duration::from_millis(5)).unwrap().0, 0); } else { assert!(matches!(rx.recv_timeout(Duration::from_millis(5)), Err(RecvTimeoutError::Timeout))); assert!(matches!(rx.try_recv(), Err(TryRecvError::Empty))); }
        drop(rx);
        match tx.try_send(item(7)) { Err(TrySendError::Disconnected(i)) => assert_eq!(i.0, 7), x => panic!("{x:?}") }
        assert_eq!(tx.send(item(8)).unwrap_err().0.0, 8);
        drop(tx);
        assert_eq!(Arc::strong_count(&one), 1, "what was left in it is dropped");
        let (tx, rx) = channel::<()>(); tx.send(()).unwrap(); assert_eq!(rx.recv(), Ok(())); drop(tx); assert_eq!(rx.recv(), Err(RecvError));
        println!("channel {cap:?}: ok");
    }
}
