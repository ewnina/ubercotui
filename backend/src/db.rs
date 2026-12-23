use sqlx::{Executor, PgPool, postgres::PgPoolOptions};

pub async fn conectar(url: &str) -> Result<PgPool, sqlx::Error> {
    let pool = PgPoolOptions::new()
        .max_connections(8)
        .after_connect(|c, _| {
            Box::pin(async move {
                // PostGIS vive en "extensions", como recomienda Supabase.
                c.execute("set search_path to public, extensions").await?;
                Ok(())
            })
        })
        .connect(url)
        .await?;
    sqlx::migrate!().run(&pool).await?;
    Ok(pool)
}
