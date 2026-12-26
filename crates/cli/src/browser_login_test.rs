use super::*;

async fn browse(port: u16, target: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!("GET {target} HTTP/1.1\r\nhost: x\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}

async fn listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, port)
}

#[tokio::test]
async fn only_the_own_login_is_accepted() {
    let (listener, port) = listener().await;
    let browser = async {
        // Browsers open connections in advance.
        let _unused = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        for target in ["/favicon.ico", "/?code=evil", "/?state=other&code=evil"] {
            assert!(browse(port, target).await.starts_with("HTTP/1.1 404"));
        }
        browse(port, "/?state=mine&code=good").await
    };
    let (code, page) = tokio::join!(wait_for_code(&listener, "mine"), browser);
    assert_eq!(code.unwrap(), "good");
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
}

#[tokio::test]
async fn a_problem_ends_the_login() {
    let (listener, port) = listener().await;
    let browser = browse(port, "/?state=mine&error=not-set-up");
    let (code, _) = tokio::join!(wait_for_code(&listener, "mine"), browser);
    let problem = code.unwrap_err().to_string();
    assert_eq!(problem, "the login did not work: this server has no login");
}
