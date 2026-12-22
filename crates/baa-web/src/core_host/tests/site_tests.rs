use super::*;

#[gpui::test]
fn the_engine_names_the_site(cx: &mut TestAppContext) {
    let env = Env::new(cx);
    assert_eq!(env.host.site_of("mail.google.com"), "google.com");
    assert_eq!(env.host.site_of("example.com"), "example.com");
    assert_eq!(env.host.site_of("long.test"), "long.test", "a cut answer is not a site");
}
