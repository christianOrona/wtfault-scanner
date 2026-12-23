//! A pretend Google to sync against, without an account.
//!
//!     cargo run -p aim-sync --features fake-google --example fake_google
//!
//! Then start the app with `AIM_GOOGLE_ENDPOINT` set to the address it
//! prints, `AIM_GOOGLE_CLIENT_ID=fake-client` and
//! `AIM_GOOGLE_CLIENT_SECRET=fake-secret`. Nothing it is given is kept once it
//! stops.

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let address = std::env::args().nth(1).unwrap_or_else(|| "127.0.0.1:8799".into());
    let google = aim_sync::fake::FakeGoogle::start_on(&address).await?;
    println!("Fake Google at {}", google.endpoints().api);
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let names: Vec<String> =
            google.files().iter().filter(|f| !f.trashed).map(|f| f.name.clone()).collect();
        println!("{} requests; holding {names:?}", google.drive_requests());
    }
}
