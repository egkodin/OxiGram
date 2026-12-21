use futures::StreamExt as _;
use std::{thread, time::Duration};
use tg::Runtime;

fn main() {
    let runtime = Runtime::start().expect("receive runtime");
    for _ in 0..2 {
        let (client, mut updates) = runtime.create_client();
        futures::executor::block_on(async {
            client
                .request(&td_api::functions::Close {})
                .await
                .expect("close client");
            while updates.next().await.is_some() {}
        });
    }
    thread::sleep(Duration::from_millis(50));
    let start = std::time::Instant::now();
    runtime.stopper().stop();
    println!("last client closed to receiver stop: {:?}", start.elapsed());
}
