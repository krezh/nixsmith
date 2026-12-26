use super::*;
use crate::Patience;

#[test]
fn any_name_fits_into_the_address() {
    let connection = Connection::new("http://server/cache/main", None, Patience::None).unwrap();
    let path: StorePath = format!("{}-a?b+c=d.patch", "0".repeat(32)).parse().unwrap();
    let request = connection.request(Method::PUT, &endpoint(&path));
    let request = request.build().unwrap();
    assert_eq!(request.url().query(), None);
    let expected = format!(
        "/cache/main/upload/paths/{}-a%3Fb%2Bc%3Dd.patch",
        "0".repeat(32)
    );
    assert_eq!(request.url().path(), expected);
}
