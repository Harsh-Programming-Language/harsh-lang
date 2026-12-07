# 13. Threads and channels

```rust harsh
use std.thread
use std.sync.mpsc

fn main$:
    // A thread takes a closure. `move` hands it what it captures.
    let handle = thread.spawn move ||:
        let mut total = 0
        for i in 1..=10:
            total += i
        total

    // `join` waits for it and gives back what it returned.
    let total = handle <- join$ <- unwrap$
    println! "the thread counted {total}"

    // A channel carries values between threads.
    let ( tx, rx ) = mpsc.channel$
    for id in 0..3:
        let tx = tx <- clone$
        // Bound to `_`: the block's last expression is its value, and here
        // the handle is not wanted, so the binding discards it.
        thread.spawn move ||:
            tx <- send (id * id) <- unwrap$
        ()
    drop tx

    let mut got: Vec<i32> = rx <- iter$ <- collect$
    got <- sort$
    println! "{:?}" got
```

```text
the thread counted 55
[0, 1, 4]
```

`thread.spawn` takes a closure, and `move` hands it what it captured. Note the
spelling: `thread.spawn move ||:` with the body beneath — a closure is a
trailing argument that owns its block, and `move` before the bars is part of
it.

`join$` waits and gives back whatever the closure returned.

A channel is a pair: `tx` to send, `rx` to receive. Every thread gets its own
clone of `tx`, and the original is dropped so the receiver knows when the last
one is gone.

One Harsh detail worth the line it costs: the `()` after `thread.spawn …`.
A block's value is its last line, and without the `()` the loop body would
be trying to return a `JoinHandle`, and rustc would say so. The `()` says
the body is worth nothing; it goes on the line after the closure's body, at
the call's own column. (`let _ = thread.spawn …` compiles too, but means
something else: binding to `_` drops the value at once — what you want for a
guard you mean to release, not for a value you merely ignore.)
