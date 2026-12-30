// SPDX-License-Identifier: MIT

use std::time::Duration;

use bfte_node_ui_axum::get_tcp_listener;
use tokio::net::TcpStream;

#[tokio::test]
async fn live_tcp_listener_excludes_a_second_bind() {
    let listener = get_tcp_listener("127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();

    assert!(get_tcp_listener(addr).await.is_err());

    tokio::time::timeout(Duration::from_secs(5), async {
        let client = TcpStream::connect(addr).await.unwrap();
        let (_, peer) = listener.accept().await.unwrap();
        assert_eq!(peer, client.local_addr().unwrap());
    })
    .await
    .expect("original listener remains reachable");
}
