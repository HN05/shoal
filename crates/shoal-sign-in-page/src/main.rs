//! A page that signs in through a gateway with `shoal-client`, calls Shoal,
//! renews and signs out, to try the browser's side of
//! `docs/design/gateway.md` by hand. `shoal-gateway`'s test
//! `serve_a_gateway_for_the_sign_in_page` serves a gateway it signs in
//! through, and says how.

#[cfg(target_arch = "wasm32")]
mod page;

fn main() {
    #[cfg(target_arch = "wasm32")]
    page::start();
}
