use std::fs;
use std::time::Duration;
use std::{net::SocketAddr, path::PathBuf, time::UNIX_EPOCH};
use std::sync::{Arc, LazyLock};
use std::process::Stdio;

use regex::Regex;

use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::select;
use axum::Router;
use axum::extract::Extension;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::{Html,IntoResponse};
use axum::routing::{any,get};
use tokio::time::timeout;
use tower_http::services::ServeDir;
use minijinja::{Environment, context};

use serde_json::{Value, json};

use md5;

static DATA_DIR: &str = "compile_data/";
static DATA_DIR_BUFFER: LazyLock<PathBuf> = LazyLock::new(|| PathBuf::from(DATA_DIR));
// TODO: Timeout autotest, turn off sleep forbid and test sleep code.
static FORBIDEN_KEYWORDS: [&str; 5] = ["sleep", "shell", "call", "world", "#"];
static WORLD_NEW:LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/world/New\(\)").unwrap());
static DREAM_DAEMON_TIMEOUT: u64 = 250;

async fn index(Extension(env): Extension<Arc<Environment<'_>>>) -> Html<String> {
	let tmpl = env.get_template("le_compiler.html").unwrap();
	let rendered = tmpl.render(context! { name => "Rusty" }).unwrap();
	Html(rendered)
}

async fn ws_handler(ws: WebSocketUpgrade) -> impl IntoResponse {
	ws.on_upgrade(compile)
}

async fn compile(mut socket: WebSocket) {
    while let Some(msg) = socket.recv().await {
    	match msg {
    		Ok(Message::Text(text)) => {
   				println!("Ok");
	            let data:serde_json::Value =
	                serde_json::from_str(&text).unwrap_or(json!({}));
	            if let Some(code) = data.get("data_to_compile")
				{
	                if let Some(code_str) = code.as_str()
					{
	                    compile_code(&mut socket, code_str).await;
	                }
				}
	        },
			Err(e) => {
				println!("Compile Socket Error: {}", e);
			},
			Ok(signal) => {
				println!("Signal: {:?}", signal)
			}
    	}
    }
    println!("User disconnected");
}

async fn send(socket: &mut WebSocket, message: &str) {
	match socket.send(Message::from(message)).await{
		Ok(()) => (),
		Err(e) => println!("Error: {}", e)
	};
}
async fn send_json(socket: &mut WebSocket, message: Value) {
	send(socket, message.to_string().as_str()).await;
}

async fn compile_code(ws: &mut WebSocket, code: &str) {
	for keyword in FORBIDEN_KEYWORDS {
		if code.contains(keyword)
		{
			send(ws, &format!("Error: Security violation: {} in code.", keyword)).await;
			return
		}
	}
	if WORLD_NEW.is_match(code)
	{
		send(ws, "Error: Security violation: /world/New() (Use MAIN instead).").await;
		return
	}
	let template = match fs::read_to_string(DATA_DIR_BUFFER.join("template.dme")) {
        Ok(t) => t,
        Err(_) => {
            send(ws, "Template missing").await;
            return;
        }
    };
	let date = match std::time::SystemTime::now().duration_since(UNIX_EPOCH){
		Ok(d) => d,
		Err(e) => panic!("TIME ERROR: {e}."),
	}.as_secs();
	let cid = format!("{:x}", md5::compute(format!("{}{}", date, code)));
	let dir_path = DATA_DIR_BUFFER.join(format!("{}/", cid));
	let dme_path = dir_path.join("template.dme");
	let dmb_path = dir_path.join("template.dmb");
	let code_path = dir_path.join("code.dm");
	fs::create_dir_all(&dir_path).unwrap();
	// fs::write(dir_path + "/" + cid.as_str() + ".dme", template.replace("%FILENAME%", &cid))
	// 	.expect("Failed to write dme file");
	fs::write(&dme_path, template)
		.expect("Failed to write dme file");
	fs::write(&code_path, code)
		.expect("Failed to write code file");
	let dm: &str;
	let dd: &str;
	#[cfg(target_os = "windows")]
	{
		dm = "dm";
		dd = "dd";
	}
	#[cfg(target_os = "linux")]
	{
		dm = "DreamMaker";
		dd = "DreamDaemon";
	}
	run_cmd_and_out(ws, &mut create_piped_process(Command::new(&dm).arg(format!("{}", &dme_path.display())))).await;
	send_json(ws, json!({"logdata": "Running DreamDaemon...\n---\n"})).await;
	timeout_process_run_and_out(ws,
		&mut create_piped_process(Command::new(&dd).arg(format!("{}", &dmb_path.display()))),
		DREAM_DAEMON_TIMEOUT
	).await;
	send_json(ws, json!({"logdata": "---", "unlock": true})).await;
	match fs::remove_dir_all(&dir_path) {
		Ok(_) => {}
		Err(e) => {
			panic!("Failed to remove dir {}: {}", &dir_path.display(), e);
		}
	}
}
fn create_piped_process(cmd: &mut Command) -> Child {
	match cmd
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
	{
		Ok(cmp) => cmp,
		Err(e) => {panic!("Failed to spawn dm process: {e}")}
	}
}

async fn run_cmd_and_out(ws:&mut WebSocket, process: &mut Child) {
	println!("$$$");
	let stdout = process.stdout.take().unwrap();
	let stderr = process.stderr.take().unwrap();

	let mut out_lines = BufReader::new(stdout).lines();
	let mut err_lines = BufReader::new(stderr).lines();
	loop {
		select! {
			l = out_lines.next_line() => { if !handle_logline(l, ws, "out").await { break; } }
			l = err_lines.next_line() => { if !handle_logline(l, ws, "err").await { break; } }
		}
	}

}
async fn timeout_process_run_and_out(ws: &mut WebSocket, cmd: &mut Child, timeout_time: u64) {
	let result = timeout(Duration::from_millis(timeout_time), async {
		run_cmd_and_out(ws, cmd).await;
	});
	match result.await {
		Ok(_) => {}
		Err(_) => {
			cmd.kill().await.expect("ERR: FAILED TO KILL DD PROCESS.");
			send_json(ws, json!({"logdata": "Process killed by timeout\n"})).await;
		}
	}
}

async fn handle_logline(
    res: Result<Option<String>, std::io::Error>,
    ws: &mut WebSocket,
    prefix: &str,
) -> bool {
    match res {
        Ok(Some(l)) => {
            send_json(ws, json!({"logdata": format!("{l}\n")})).await;
            true
        }
        Ok(None) => false, // поток закончился
        Err(e) => {
            panic!("Failed to read {prefix}: {e}");
        }
    }
}

#[tokio::main]
async fn main()
{
	let addr = SocketAddr::from(([127, 0, 0, 1], 3030));

	let mut env = Environment::new();
	env.set_loader(minijinja::path_loader("front/templates/"));

	let shared_env = Arc::new(env);

	let app = Router::new()
		.route("/", get(index))
		.route("/ws/compile/", any(ws_handler))
		.nest_service("/static", ServeDir::new("front/"))
		.layer(Extension(shared_env));
	let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
	println!("http://{}", addr);
	axum::serve(
		listener,
		app.into_make_service_with_connect_info::<SocketAddr>()
	).await.unwrap();
}
