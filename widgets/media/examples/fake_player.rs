use mpris_server::{Metadata, PlaybackStatus, Player, Time};

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let title = args.next().unwrap_or_else(|| "test track".into());
    let artist = args.next().unwrap_or_else(|| "test artist".into());
    let art = args.next();

    let local = tokio::task::LocalSet::new();
    local
        .run_until(async move {
            let mut meta = Metadata::builder()
                .trackid(mpris_server::TrackId::try_from("/org/slate/track/1").unwrap())
                .title(title)
                .artist([artist])
                .album("fake album")
                .length(Time::from_secs(215));
            if let Some(art) = art {
                meta = meta.art_url(format!("file://{art}"));
            }
            let player = Player::builder("slatefake")
                .identity("Fake Player")
                .can_play(true)
                .can_pause(true)
                .can_go_next(true)
                .can_go_previous(true)
                .can_seek(true)
                .playback_status(PlaybackStatus::Playing)
                .position(Time::from_secs(83))
                .metadata(meta.build())
                .build()
                .await?;
            eprintln!("fake player up");
            player.run().await;
            anyhow::Ok(())
        })
        .await
}
