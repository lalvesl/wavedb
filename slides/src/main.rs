//! `slides --dir docs/presentation --addr 127.0.0.1:8080`

use std::path::PathBuf;

use actix_web::{App, HttpResponse, HttpServer, web};
use slides::{DEFAULT_LANG, RenderError, render_page, resolve_inside};

struct State {
    dir: PathBuf,
}

fn redirect(to: &str) -> HttpResponse {
    HttpResponse::Found()
        .insert_header(("Location", to))
        .finish()
}

async fn root() -> HttpResponse {
    redirect(&format!("/{DEFAULT_LANG}/"))
}

async fn lang_no_slash(lang: web::Path<String>) -> HttpResponse {
    redirect(&format!("/{lang}/"))
}

async fn page(
    state: web::Data<State>,
    lang: web::Path<String>,
) -> HttpResponse {
    match render_page(&state.dir, &lang) {
        Ok(html) => HttpResponse::Ok()
            .content_type("text/html; charset=utf-8")
            .insert_header(("Cache-Control", "no-store"))
            .body(html),
        Err(RenderError::UnknownLanguage(l)) => {
            HttpResponse::NotFound().body(format!("unknown language `{l}`"))
        }
        Err(e) => {
            eprintln!("slides: {e}");
            HttpResponse::InternalServerError().body(e.to_string())
        }
    }
}

fn content_type(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()) {
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("html") => "text/html; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("json") => "application/json",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

async fn asset(
    state: web::Data<State>,
    path: web::Path<String>,
) -> HttpResponse {
    let Ok(file) = resolve_inside(&state.dir, &path) else {
        return HttpResponse::NotFound().finish();
    };
    match std::fs::read(&file) {
        Ok(bytes) if file.is_file() => HttpResponse::Ok()
            .content_type(content_type(&file))
            .insert_header(("Cache-Control", "no-store"))
            .body(bytes),
        _ => HttpResponse::NotFound().finish(),
    }
}

fn parse_args() -> Result<(PathBuf, String), String> {
    let mut dir = PathBuf::from("docs/presentation");
    let mut addr = String::from("127.0.0.1:8080");
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--dir" => dir = args.next().ok_or("--dir needs a value")?.into(),
            "--addr" => addr = args.next().ok_or("--addr needs a value")?,
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    Ok((dir, addr))
}

#[actix_web::main]
async fn main() -> std::io::Result<()> {
    let (dir, addr) = match parse_args() {
        Ok(v) => v,
        Err(e) => {
            eprintln!(
                "slides: {e}\nusage: slides [--dir docs/presentation] [--addr 127.0.0.1:8080]"
            );
            std::process::exit(2);
        }
    };
    println!("serving {} on http://{addr}/", dir.display());
    let state = web::Data::new(State { dir });
    HttpServer::new(move || {
        App::new()
            .app_data(state.clone())
            .route("/", web::get().to(root))
            .route("/assets/{path:.*}", web::get().to(asset))
            .route("/{lang}", web::get().to(lang_no_slash))
            .route("/{lang}/", web::get().to(page))
    })
    .bind(addr)?
    .run()
    .await
}
