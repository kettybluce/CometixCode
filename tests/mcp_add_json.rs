use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const FAKE_TOKEN: &str = "cometix-stdin-test-token";
const STDIO_CONFIG: &str = r#"{"command":"example-mcp-server"}"#;

struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    cwd: PathBuf,
    home: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let root =
            std::env::temp_dir().join(format!("cometix-mcp-add-json-{}", uuid::Uuid::new_v4()));
        let repo = root.join("repo");
        let fixture = Self {
            cwd: repo.join("nested"),
            home: root.join("config"),
            repo,
            root,
        };
        fs::create_dir_all(fixture.repo.join(".git")).unwrap();
        fs::create_dir_all(&fixture.cwd).unwrap();
        fs::create_dir(&fixture.home).unwrap();
        fixture
    }

    fn global_file(&self) -> PathBuf {
        self.home.join(".claude.json")
    }

    fn project_file(&self) -> PathBuf {
        self.cwd.join(".mcp.json")
    }

    fn run(&self, args: &[&str], stdin: Option<&[u8]>, env: &[(&str, &str)]) -> Output {
        self.run_command(&["mcp", "add-json"], args, stdin, env)
    }

    fn run_command(
        &self,
        command_args: &[&str],
        args: &[&str],
        stdin: Option<&[u8]>,
        env: &[(&str, &str)],
    ) -> Output {
        let mut command = self.command(command_args, args, env);

        let Some(input) = stdin else {
            return command.stdin(Stdio::null()).output().unwrap();
        };
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        child.wait_with_output().unwrap()
    }

    fn spawn_command(&self, command_args: &[&str], args: &[&str], env: &[(&str, &str)]) -> Child {
        self.command(command_args, args, env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn command(&self, command_args: &[&str], args: &[&str], env: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cometix"));
        command
            .args(command_args)
            .args(args)
            .current_dir(&self.cwd)
            .env_clear()
            .env("HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("CLAUDE_CONFIG_DIR", &self.home)
            .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
            .envs(env.iter().copied());
        command
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn mcp_server_key(name: &str, transport: &str, url: &str) -> String {
    mcp_server_key_with_headers(name, transport, url, json!({}))
}

fn mcp_server_key_with_headers(name: &str, transport: &str, url: &str, headers: Value) -> String {
    let config_json = serde_json::json!({
        "type": transport,
        "url": url,
        "headers": headers
    })
    .to_string();
    let digest = Sha256::digest(config_json.as_bytes());
    let hash = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("{name}|{hash}")
}

fn read_http_request(stream: &mut TcpStream) -> (String, String, String) {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader.read_line(&mut request_line).unwrap();
    let mut content_length = 0;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':')
            && key.eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse::<usize>().unwrap();
        }
    }
    let mut body = vec![0; content_length];
    reader.read_exact(&mut body).unwrap();
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap().to_string();
    let path = parts.next().unwrap().to_string();
    (method, path, String::from_utf8(body).unwrap())
}

fn respond_json(stream: &mut TcpStream, status: &str, body: &Value) {
    let body = serde_json::to_vec(body).unwrap();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .unwrap();
    stream.write_all(&body).unwrap();
}

fn spawn_standard_oauth_fixture(
    listener: TcpListener,
    origin: String,
    expected_revocations: usize,
) -> std::thread::JoinHandle<Vec<String>> {
    std::thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut requests = Vec::new();
        let mut completed = 0;
        while Instant::now() < deadline {
            let (mut stream, _) = match listener.accept() {
                Ok(accepted) => accepted,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                Err(error) => panic!("OAuth fixture accept failed: {error}"),
            };
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let (method, path, body) = read_http_request(&mut stream);
            requests.push(format!("{method} {path}"));
            if method == "POST" && path == "/token" {
                assert!(body.contains("grant_type=authorization_code"));
                assert!(body.contains("code=fixture-code"));
                respond_json(
                    &mut stream,
                    "200 OK",
                    &json!({
                        "access_token": "fixture-access-token",
                        "refresh_token": "fixture-refresh-token",
                        "token_type": "Bearer",
                        "expires_in": 3600,
                        "scope": "read write"
                    }),
                );
                completed = 1;
            } else if method == "POST" && path == "/revoke" {
                assert!(body.contains("token_type_hint="));
                respond_json(&mut stream, "200 OK", &json!({}));
                completed += 1;
            } else if method == "GET" && path.contains("oauth-protected-resource") {
                let resource = if path.ends_with("/mcp") {
                    format!("{origin}/mcp")
                } else {
                    format!("{origin}/")
                };
                respond_json(
                    &mut stream,
                    "200 OK",
                    &json!({
                        "resource": resource,
                        "authorization_servers": [format!("{origin}/")],
                        "scopes_supported": ["read", "write"]
                    }),
                );
            } else if method == "GET" && path.contains("oauth-authorization-server") {
                respond_json(
                    &mut stream,
                    "200 OK",
                    &json!({
                        "issuer": format!("{origin}/"),
                        "authorization_endpoint": format!("{origin}/authorize"),
                        "token_endpoint": format!("{origin}/token"),
                        "revocation_endpoint": format!("{origin}/revoke"),
                        "token_endpoint_auth_methods_supported": ["none"],
                        "revocation_endpoint_auth_methods_supported": ["none"],
                        "scopes_supported": ["read", "write"]
                    }),
                );
            } else {
                write!(
                    stream,
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .unwrap();
            }
            if completed > 0 && completed >= expected_revocations {
                break;
            }
        }
        requests
    })
}

fn assert_exit(output: Output, success: bool) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stdout.contains(FAKE_TOKEN) && !stderr.contains(FAKE_TOKEN),
        "the CLI exposed the token in its output"
    );
    assert_eq!(
        output.status.success(),
        success,
        "unexpected status {}\nstdout: {stdout}\nstderr: {stderr}",
        output.status
    );
    if !success {
        assert!(
            !stderr.trim().is_empty(),
            "failure did not include a diagnostic"
        );
    }
}

#[test]
fn stdin_adds_to_local_scope_under_git_root() {
    let fixture = Fixture::new();
    let path = fixture.global_file();
    let project_key = fixture
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .replace('\\', "/");
    let mut expected = json!({
        "otherToolSetting": true,
        "mcpServers": {"global-docs": {"command": "existing-server"}},
        "projects": {
            (project_key.as_str()): {
                "otherProjectSetting": [1, 2],
                "mcpServers": {"existing": {"command": "existing-local-server"}}
            }
        }
    });
    fs::write(&path, serde_json::to_vec(&expected).unwrap()).unwrap();

    let server = json!({
        "type": "http",
        "url": "https://example.invalid/mcp",
        "headers": {"Authorization": format!("Bearer {FAKE_TOKEN}")}
    });
    let input = format!("\n{server:#}\n");
    assert_exit(
        fixture.run(
            &["docs", "-"],
            Some(input.as_bytes()),
            &[("CLAUDECODE", "1")],
        ),
        true,
    );

    expected["projects"][project_key.as_str()]["mcpServers"]["docs"] = server;
    assert_eq!(read_json(&path), expected);
    assert!(!fixture.project_file().exists());
}

#[test]
fn inline_json_adds_to_user_and_project_scopes() {
    let fixture = Fixture::new();
    assert_exit(
        fixture.run(&["stdio-docs", STDIO_CONFIG, "--scope=user"], None, &[]),
        true,
    );
    let global_path = fixture.global_file();
    let global_before_project_add = fs::read(&global_path).unwrap();
    let global = read_json(&global_path);
    assert_eq!(
        global["mcpServers"]["stdio-docs"]["command"],
        "example-mcp-server"
    );
    assert_eq!(global["mcpServers"]["stdio-docs"]["args"], json!([]));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&global_path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    let project_path = fixture.project_file();
    let mut expected = json!({
        "$schema": "https://example.invalid/schema.json",
        "servers": {"other-cli": {"command": "other-tool"}},
        "mcpServers": {"existing": {"command": "existing-server"}}
    });
    fs::write(&project_path, serde_json::to_vec(&expected).unwrap()).unwrap();
    assert_exit(
        fixture.run(
            &[
                "-s",
                "project",
                "http-docs",
                r#"{"type":"streamable-http","url":"https://example.invalid/mcp"}"#,
            ],
            None,
            &[],
        ),
        true,
    );
    expected["mcpServers"]["http-docs"] =
        json!({"type": "http", "url": "https://example.invalid/mcp"});
    assert_eq!(read_json(&project_path), expected);
    assert!(!fixture.repo.join(".mcp.json").exists());
    assert_eq!(fs::read(global_path).unwrap(), global_before_project_add);
}

#[test]
fn mcp_add_writes_stdio_server_with_env_and_subprocess_args() {
    let fixture = Fixture::new();
    let output = fixture.run_command(
        &["mcp", "add"],
        &[
            "demo",
            "-e",
            "API_KEY=secret-value",
            "--",
            "node",
            "server.js",
            "--flag",
        ],
        None,
        &[],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains(
        "Added stdio MCP server demo with command: node server.js --flag to local config"
    ));
    assert!(stdout.contains("File modified:"));
    assert!(stderr.is_empty(), "stderr={stderr}");
    let project_key = fixture
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let saved = read_json(&fixture.global_file());
    assert_eq!(
        saved["projects"][&project_key]["mcpServers"]["demo"],
        json!({
            "type": "stdio",
            "command": "node",
            "args": ["server.js", "--flag"],
            "env": {"API_KEY": "secret-value"}
        })
    );
    assert!(!stdout.contains("secret-value"));
    assert!(!stderr.contains("secret-value"));
}

#[test]
fn mcp_add_writes_project_http_server_with_headers_and_oauth() {
    let fixture = Fixture::new();
    let output = fixture.run_command(
        &["mcp", "add"],
        &[
            "--scope",
            "project",
            "--transport",
            "http",
            "remote",
            "https://example.invalid/mcp",
            "--header",
            "X-Key: abc",
            "--header",
            "Authorization: Bearer secret-value",
            "--client-id",
            "client-id",
            "--callback-port",
            "4312",
            "--client-secret",
        ],
        None,
        &[("MCP_CLIENT_SECRET", "secret-value")],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains(
        "Added HTTP MCP server remote with URL: https://example.invalid/mcp to project config"
    ));
    assert!(stdout.contains("\"Authorization\": \"[REDACTED]\""));
    assert!(stdout.contains("\"X-Key\": \"abc\""));
    assert!(!stdout.contains("secret-value"));
    assert!(stderr.is_empty(), "stderr={stderr}");
    assert_eq!(
        read_json(&fixture.project_file())["mcpServers"]["remote"],
        json!({
            "type": "http",
            "url": "https://example.invalid/mcp",
            "headers": {
                "X-Key": "abc",
                "Authorization": "Bearer secret-value"
            },
            "oauth": {"clientId": "client-id", "callbackPort": 4312}
        })
    );
    let server_key = mcp_server_key_with_headers(
        "remote",
        "http",
        "https://example.invalid/mcp",
        json!({
            "Authorization": "Bearer secret-value",
            "X-Key": "abc"
        }),
    );
    assert_eq!(
        read_json(&fixture.home.join(".credentials.json"))["mcpOAuthClientConfig"][&server_key]["clientSecret"],
        "secret-value"
    );
}

#[test]
fn mcp_add_writes_user_sse_server_and_streamable_http_alias() {
    let fixture = Fixture::new();
    let sse = fixture.run_command(
        &["mcp", "add"],
        &[
            "--scope=user",
            "--transport",
            "sse",
            "events",
            "https://example.invalid/sse",
        ],
        None,
        &[],
    );
    assert!(
        sse.status.success(),
        "{}",
        String::from_utf8_lossy(&sse.stderr)
    );
    let alias = fixture.run_command(
        &["mcp", "add"],
        &[
            "--scope",
            "user",
            "--transport",
            "streamable-http",
            "http-events",
            "https://example.invalid/mcp",
        ],
        None,
        &[],
    );
    assert!(
        alias.status.success(),
        "{}",
        String::from_utf8_lossy(&alias.stderr)
    );
    let saved = read_json(&fixture.global_file());
    assert_eq!(
        saved["mcpServers"]["events"],
        json!({"type": "sse", "url": "https://example.invalid/sse"})
    );
    assert_eq!(
        saved["mcpServers"]["http-events"],
        json!({"type": "http", "url": "https://example.invalid/mcp"})
    );
}

#[test]
fn mcp_add_rejects_invalid_arguments_without_creating_configuration() {
    let fixture = Fixture::new();
    for args in [
        vec!["--bogus", "demo", "cmd"],
        vec!["demo", "-e", "NOEQUAL", "--", "cmd"],
        vec!["--transport", "http", "demo", "url", "--header", "NoColon"],
        vec!["--transport", "ws", "demo", "url"],
        vec!["bad-name!", "cmd"],
    ] {
        let output = fixture.run_command(&["mcp", "add"], &args, None, &[]);
        assert!(!output.status.success(), "args={args:?}");
        assert!(!String::from_utf8_lossy(&output.stderr).trim().is_empty());
    }
    assert!(!fixture.global_file().exists());
    assert!(!fixture.project_file().exists());
}

#[test]
fn mcp_add_rejects_duplicate_server_in_the_requested_scope() {
    let fixture = Fixture::new();
    let first = fixture.run_command(&["mcp", "add"], &["demo", "cmd"], None, &[]);
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let second = fixture.run_command(&["mcp", "add"], &["demo", "other"], None, &[]);
    assert!(!second.status.success());
    assert_eq!(
        String::from_utf8_lossy(&second.stderr).trim(),
        "MCP server demo already exists in local config"
    );
    assert_eq!(
        read_json(&fixture.global_file())["projects"]
            .as_object()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn mcp_logout_clears_tokens_preserves_client_config_and_is_idempotent() {
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let url = format!("{origin}/mcp");
    let add = fixture.run_command(
        &["mcp", "add"],
        &["--transport", "http", "remote", &url],
        None,
        &[],
    );
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );
    let key = mcp_server_key("remote", "http", &url);
    let server = spawn_standard_oauth_fixture(listener, origin.clone(), 2);
    let credentials = json!({
        "mcpOAuth": {
            (key.as_str()): {
                "serverName": "remote",
                "serverUrl": url,
                "accessToken": "access-secret",
                "refreshToken": "refresh-secret",
                "clientId": "client-id",
                "expiresAt": 9999999999999u64,
                "discoveryState": {"authorizationServerUrl": format!("{origin}/")}
            }
        },
        "mcpOAuthClientConfig": {
            (key.as_str()): {"clientSecret": "client-secret"}
        },
        "other": {"keep": true}
    });
    fs::write(
        fixture.home.join(".credentials.json"),
        serde_json::to_vec(&credentials).unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(&["mcp", "logout"], &["remote"], None, &[]);
    let requests = server.join().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Signed out of \"remote\". Run `claude mcp login remote` to authenticate again.\n"
    );
    let saved = read_json(&fixture.home.join(".credentials.json"));
    assert!(saved["mcpOAuth"].get(&key).is_none());
    assert_eq!(
        saved["mcpOAuthClientConfig"][&key]["clientSecret"],
        "client-secret"
    );
    assert_eq!(saved["other"]["keep"], true);
    assert_eq!(
        requests
            .iter()
            .filter(|request| request.as_str() == "POST /revoke")
            .count(),
        2,
        "expected refresh and access tokens to be revoked locally, got {requests:?}"
    );

    let repeated = fixture.run_command(&["mcp", "logout"], &["remote"], None, &[]);
    assert!(repeated.status.success());
    assert_eq!(repeated.stdout, output.stdout);
}

#[test]
fn mcp_login_completes_oauth_against_a_local_server_with_manual_callback() {
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let server_url = format!("{origin}/mcp");
    let callback_port_guard = TcpListener::bind("127.0.0.1:0").unwrap();
    let callback_port = callback_port_guard.local_addr().unwrap().port();
    let callback_port_text = callback_port.to_string();
    let add = fixture.run_command(
        &["mcp", "add"],
        &[
            "--transport",
            "http",
            "--client-id",
            "fixture-client",
            "--callback-port",
            &callback_port_text,
            "remote",
            &server_url,
        ],
        None,
        &[],
    );
    assert!(
        add.status.success(),
        "{}",
        String::from_utf8_lossy(&add.stderr)
    );

    let server = spawn_standard_oauth_fixture(listener, origin, 1);
    drop(callback_port_guard);
    let mut child = fixture.spawn_command(&["mcp", "login"], &["remote", "--no-browser"], &[]);
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut output = String::new();
    let mut authorization_url = None;
    let mut waiting_for_callback = false;
    loop {
        let mut line = String::new();
        let bytes = stdout.read_line(&mut line).unwrap();
        if bytes == 0 {
            break;
        }
        if let Some(value) = line
            .trim_end()
            .strip_prefix("Authorization URL for \"remote\": ")
        {
            authorization_url = Some(url::Url::parse(value).unwrap());
        }
        if line.contains("Paste the redirect URL here:") {
            waiting_for_callback = true;
            output.push_str(&line);
            break;
        }
        output.push_str(&line);
    }

    let authorization_url = authorization_url.expect("OAuth authorization URL should be printed");
    assert!(waiting_for_callback, "{output}");
    let state = authorization_url
        .query_pairs()
        .find(|(name, _)| name == "state")
        .map(|(_, value)| value.into_owned())
        .unwrap();
    let redirect_uri = authorization_url
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")
        .map(|(_, value)| value.into_owned())
        .unwrap();
    let mut callback_url = url::Url::parse(&redirect_uri).unwrap();
    callback_url
        .query_pairs_mut()
        .append_pair("code", "fixture-code")
        .append_pair("state", &state);
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{callback_url}").unwrap();
    drop(stdin);
    stdout.read_to_string(&mut output).unwrap();
    let status = child.wait().unwrap();
    let server_requests = server.join().unwrap();
    let stderr = {
        let mut stderr = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        stderr
    };

    assert!(status.success(), "stdout={output}\nstderr={stderr}");
    assert!(output.contains("Successfully authenticated with \"remote\"."));
    assert!(!output.contains("fixture-access-token"));
    assert!(!stderr.contains("fixture-access-token"));
    assert!(
        server_requests
            .iter()
            .any(|request| request == "GET /.well-known/oauth-authorization-server"),
        "{server_requests:?}"
    );
    assert!(
        server_requests
            .iter()
            .any(|request| request == "POST /token"),
        "{server_requests:?}"
    );

    let key = mcp_server_key("remote", "http", &server_url);
    let credentials = read_json(&fixture.home.join(".credentials.json"));
    assert_eq!(
        credentials["mcpOAuth"][&key]["accessToken"],
        "fixture-access-token"
    );
    assert_eq!(
        credentials["mcpOAuth"][&key]["refreshToken"],
        "fixture-refresh-token"
    );
    assert_eq!(credentials["mcpOAuth"][&key]["scope"], "read write");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(fixture.home.join(".credentials.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn mcp_login_reports_missing_and_stdio_servers_without_starting_oauth() {
    let fixture = Fixture::new();
    let missing = fixture.run_command(&["mcp", "login"], &["missing", "--no-browser"], None, &[]);
    assert!(!missing.status.success());
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr).trim(),
        "No MCP server named \"missing\". Run `claude mcp add` to add one."
    );

    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {"stdio": {"command": "node", "args": []}}
        }))
        .unwrap(),
    )
    .unwrap();
    let stdio = fixture.run_command(&["mcp", "login"], &["stdio", "--no-browser"], None, &[]);
    assert!(!stdio.status.success());
    assert_eq!(
        String::from_utf8_lossy(&stdio.stderr).trim(),
        "\"stdio\" doesn't support OAuth login — it's only available for HTTP and SSE servers."
    );

    let extra = fixture.run_command(
        &["mcp", "login"],
        &["missing", "unexpected", "--no-browser"],
        None,
        &[],
    );
    assert!(!extra.status.success());
    assert_eq!(
        String::from_utf8_lossy(&extra.stderr).trim(),
        "error: unexpected argument 'unexpected'"
    );

    let extra_logout =
        fixture.run_command(&["mcp", "logout"], &["missing", "unexpected"], None, &[]);
    assert!(!extra_logout.status.success());
    assert_eq!(
        String::from_utf8_lossy(&extra_logout.stderr).trim(),
        "error: unexpected argument 'unexpected'"
    );
}

#[test]
fn empty_and_oversized_stdin_are_rejected_without_creating_config() {
    let fixture = Fixture::new();
    assert_exit(fixture.run(&["docs", "-"], Some(b" \n\t"), &[]), false);
    assert!(!fixture.global_file().exists());

    let oversized = vec![b' '; 1024 * 1024 + 1];
    assert_exit(fixture.run(&["docs", "-"], Some(&oversized), &[]), false);
    assert!(!fixture.global_file().exists());
}

#[test]
fn refused_adds_leave_existing_config_bytes_unchanged() {
    let fixture = Fixture::new();
    let project_path = fixture.project_file();
    let global_path = fixture.global_file();
    let project = b"{\"mcpServers\":{\"existing\":{\"command\":\"original\"}}}\n";
    let global = b"{\"otherToolSetting\":true}\n";
    fs::write(&project_path, project).unwrap();
    fs::write(&global_path, global).unwrap();

    let malformed_input = format!(r#"{{"headers":{{"Authorization":"{FAKE_TOKEN}""#);
    assert_exit(
        fixture.run(
            &["-s", "project", "docs", "-"],
            Some(malformed_input.as_bytes()),
            &[],
        ),
        false,
    );
    for (name, payload) in [
        ("existing", STDIO_CONFIG),
        (
            "docs",
            r#"{"type":"unsupported","command":"example-mcp-server"}"#,
        ),
    ] {
        assert_exit(
            fixture.run(&["-s", "project", name, payload], None, &[]),
            false,
        );
    }
    for scope in ["local", "user", "project"] {
        assert_exit(
            fixture.run(
                &["-s", scope, "docs", STDIO_CONFIG],
                None,
                &[("COMETIX_WRITE_ENABLED", "0")],
            ),
            false,
        );
    }
    assert_eq!(fs::read(project_path).unwrap(), project);
    assert_eq!(fs::read(global_path).unwrap(), global);
}

#[test]
fn corrupt_config_is_not_replaced() {
    let fixture = Fixture::new();
    let project_path = fixture.project_file();
    let global_path = fixture.global_file();
    let invalid_project = b"{ broken project JSON";
    let invalid_global = b"{ broken global JSON";
    fs::write(&project_path, invalid_project).unwrap();
    fs::write(&global_path, invalid_global).unwrap();

    for scope in ["local", "user", "project"] {
        assert_exit(
            fixture.run(&["-s", scope, "docs", STDIO_CONFIG], None, &[]),
            false,
        );
    }
    assert_eq!(fs::read(project_path).unwrap(), invalid_project);
    assert_eq!(fs::read(global_path).unwrap(), invalid_global);
}

#[test]
fn invalid_existing_server_prevents_project_config_mutation() {
    let fixture = Fixture::new();
    let project_path = fixture.project_file();
    let original = br#"{"$schema":"https://example.invalid/schema.json","servers":{},"mcpServers":{"broken":{"type":"http"}}}"#;
    fs::write(&project_path, original).unwrap();

    assert_exit(
        fixture.run(
            &[
                "new-server",
                r#"{"command":"example-mcp-server"}"#,
                "--scope=project",
            ],
            None,
            &[],
        ),
        false,
    );
    assert_eq!(fs::read(project_path).unwrap(), original);
}

#[test]
fn mcp_list_reports_empty_configuration() {
    let fixture = Fixture::new();
    let output = fixture.run_command(&["mcp", "list"], &[], None, &[]);
    assert_exit(output, true);
}

#[test]
fn mcp_list_reports_health_and_pending_project_servers_without_secrets() {
    let fixture = Fixture::new();
    let secret = "list-secret-token";
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "broken": {
                    "command": "/bin/sh",
                    "args": ["-c", "exit 1"],
                    "env": {"TOKEN": secret}
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        fixture.project_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "pending-docs": {
                    "type": "http",
                    "url": "https://example.invalid/mcp?token=project-secret"
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(&["mcp", "list"], &[], None, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("broken: /bin/sh"), "stdout={stdout}");
    assert!(stdout.contains("× Failed to connect"), "stdout={stdout}");
    assert!(stdout.contains("pending-docs:"), "stdout={stdout}");
    assert!(stdout.contains("Pending approval"), "stdout={stdout}");
    assert!(!stdout.contains(secret));
    assert!(!stdout.contains("project-secret"));
    assert!(!stderr.contains(secret));
    assert!(!stderr.contains("project-secret"));
}

#[test]
fn mcp_list_does_not_print_failed_http_url_with_credentials() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break Some(stream),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("HTTP fixture accept failed: {error}"),
            }
        };

        if let Some(stream) = stream.as_mut() {
            stream
                .write_all(
                    b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        }
        stream.is_some()
    });

    let fixture = Fixture::new();
    let secret = "mcp-list-query-token-sentinel";
    let url = format!("http://{address}/mcp?access_token={secret}");
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "remote": {
                    "type": "http",
                    "url": url
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(&["mcp", "list"], &[], None, &[]);
    assert!(
        server.join().unwrap(),
        "MCP client did not reach the HTTP fixture"
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("remote (user) - failed"), "stdout={stdout}");
    assert!(!stdout.contains(secret));
    assert!(!stdout.contains(&url));
    assert!(!stderr.contains(secret));
    assert!(!stderr.contains(&url));
}

#[test]
fn mcp_get_reports_stdio_details_and_health() {
    let fixture = Fixture::new();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "probe": {
                    "command": "/bin/false",
                    "args": ["sentinel-arg"],
                    "env": {"SENTINEL": "sentinel-value"},
                    "timeout": 500
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(&["mcp", "get", "probe"], &[], None, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("probe:"), "stdout={stdout}");
    assert!(
        stdout.contains("Scope: User config (available in all your projects)"),
        "stdout={stdout}"
    );
    assert!(
        stdout.contains("Status: × Failed to connect"),
        "stdout={stdout}"
    );
    assert!(
        stdout.lines().any(|line| line.starts_with("  Issue: ")),
        "stdout={stdout}"
    );
    assert!(stdout.contains("Type: stdio"), "stdout={stdout}");
    assert!(stdout.contains("Command: /bin/false"), "stdout={stdout}");
    assert!(stdout.contains("Args: sentinel-arg"), "stdout={stdout}");
    assert!(
        stdout.contains("SENTINEL=sentinel-value"),
        "stdout={stdout}"
    );
    assert!(
        stdout.contains("Timeout: 500ms (ignored: below 1000ms minimum)"),
        "stdout={stdout}"
    );
    assert!(
        stdout.contains("To remove this server, run: claude mcp remove probe -s user"),
        "stdout={stdout}"
    );
    assert!(stderr.is_empty(), "stderr={stderr}");
}

#[test]
fn mcp_get_reports_normal_timeout() {
    let fixture = Fixture::new();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "probe": {
                    "command": "/bin/false",
                    "timeout": 1500
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(&["mcp", "get", "probe"], &[], None, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(stdout.contains("Timeout: 1500ms"), "stdout={stdout}");
    assert!(!stdout.contains("below 1000ms minimum"), "stdout={stdout}");
    assert!(stderr.is_empty(), "stderr={stderr}");
}

#[test]
fn mcp_get_reports_pending_project_server_without_connecting() {
    let fixture = Fixture::new();
    fs::write(
        fixture.project_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "project-probe": {"command": "/bin/false"}
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(&["mcp", "get", "project-probe"], &[], None, &[]);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(
        stdout.contains("Scope: Project config (shared via .mcp.json)"),
        "stdout={stdout}"
    );
    assert!(
        stdout.contains("Status: ⏸ Pending approval (run `claude` to approve)"),
        "stdout={stdout}"
    );
    assert!(!stdout.contains("Failed to connect"), "stdout={stdout}");
    assert!(stderr.is_empty(), "stderr={stderr}");
}

#[test]
fn mcp_get_redacts_failed_remote_issue_but_keeps_details() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break Some(stream),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        break None;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(error) => panic!("HTTP fixture accept failed: {error}"),
            }
        };

        if let Some(stream) = stream.as_mut() {
            stream
                .write_all(
                    b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        }
        stream.is_some()
    });

    let fixture = Fixture::new();
    let secret = "mcp-get-query-token-sentinel";
    let header_secret = "mcp-get-header-token-sentinel";
    let url = format!("http://{address}/mcp?access_token={secret}");
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "remote": {
                    "type": "http",
                    "url": url,
                    "headers": {"Authorization": format!("Bearer {header_secret}")}
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(&["mcp", "get", "remote"], &[], None, &[]);
    assert!(
        server.join().unwrap(),
        "MCP client did not reach the HTTP fixture"
    );

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(
        stdout.contains("Status: × Failed to connect"),
        "stdout={stdout}"
    );
    let issue = stdout
        .lines()
        .find(|line| line.starts_with("  Issue: "))
        .expect("failed remote server should report an Issue");
    assert!(!issue.contains(secret), "issue leaked query token: {issue}");
    assert!(!issue.contains(&url), "issue leaked full URL: {issue}");
    assert!(stdout.contains(&format!("URL: {url}")), "stdout={stdout}");
    assert!(
        stdout.contains(&format!("Authorization: Bearer {header_secret}")),
        "stdout={stdout}"
    );
    assert!(stderr.is_empty(), "stderr={stderr}");
}

#[test]
fn mcp_get_reports_missing_server() {
    let fixture = Fixture::new();
    let output = fixture.run_command(&["mcp", "get", "missing"], &[], None, &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.contains("No MCP server named \"missing\". Run `claude mcp add` to add one."),
        "stderr={stderr}"
    );
}

#[test]
fn mcp_remove_deletes_user_server_and_preserves_other_configuration() {
    let fixture = Fixture::new();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "otherSetting": {"keep": true},
            "mcpServers": {
                "remove-me": {"command": "/bin/false"},
                "keep-me": {"command": "/bin/false"}
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let original_project = json!({
        "otherProjectSetting": true,
        "mcpServers": {"project-keep": {"command": "/bin/false"}}
    });
    fs::write(
        fixture.project_file(),
        serde_json::to_vec(&original_project).unwrap(),
    )
    .unwrap();

    let output = fixture.run_command(
        &["mcp", "remove"],
        &["remove-me", "ignored-extra", "--scope="],
        None,
        &[],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert!(
        stdout.contains("Removed MCP server \"remove-me\" from user config"),
        "stdout={stdout}"
    );
    assert!(stdout.contains("File modified:"), "stdout={stdout}");
    let saved = read_json(&fixture.global_file());
    assert_eq!(saved["otherSetting"]["keep"], true);
    assert!(saved["mcpServers"].get("remove-me").is_none());
    assert!(saved["mcpServers"].get("keep-me").is_some());
    assert_eq!(read_json(&fixture.project_file()), original_project);
}

#[test]
fn mcp_remove_deletes_project_and_local_scopes_explicitly() {
    let fixture = Fixture::new();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "projects": {
                (fixture.repo.canonicalize().unwrap().to_string_lossy().as_ref()): {
                    "otherProjectState": 7,
                    "mcpServers": {
                        "local-me": {"command": "/bin/false"},
                        "local-keep": {"command": "/bin/false"}
                    }
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        fixture.project_file(),
        serde_json::to_vec(&json!({
            "otherProjectFileSetting": "keep",
            "mcpServers": {
                "project-me": {"command": "/bin/false"},
                "project-keep": {"command": "/bin/false"}
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let local = fixture.run_command(
        &["mcp", "remove"],
        &["local-me", "--scope", "local"],
        None,
        &[],
    );
    assert!(
        local.status.success(),
        "{}",
        String::from_utf8_lossy(&local.stderr)
    );
    assert!(String::from_utf8_lossy(&local.stdout).contains("from local config"));
    let project_key = fixture
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let global = read_json(&fixture.global_file());
    assert_eq!(global["projects"][&project_key]["otherProjectState"], 7);
    assert!(
        global["projects"][&project_key]["mcpServers"]
            .get("local-me")
            .is_none()
    );
    assert!(
        global["projects"][&project_key]["mcpServers"]
            .get("local-keep")
            .is_some()
    );

    let project = fixture.run_command(
        &["mcp", "remove"],
        &["project-me", "-s", "project"],
        None,
        &[],
    );
    let stdout = String::from_utf8_lossy(&project.stdout);
    assert!(project.status.success(), "{stdout}");
    assert!(stdout.contains("from project config"), "{stdout}");
    let saved_project = read_json(&fixture.project_file());
    assert_eq!(saved_project["otherProjectFileSetting"], "keep");
    assert!(saved_project["mcpServers"].get("project-me").is_none());
    assert!(saved_project["mcpServers"].get("project-keep").is_some());
}

#[test]
fn mcp_remove_without_scope_refuses_ambiguous_server_without_mutation() {
    let fixture = Fixture::new();
    let project_key = fixture
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let global_original = json!({
        "mcpServers": {"same": {"command": "/bin/false"}},
        "projects": {
            (project_key.as_str()): {
                "mcpServers": {"same": {"command": "/bin/false"}}
            }
        }
    });
    fs::write(
        &fixture.global_file(),
        serde_json::to_vec(&global_original).unwrap(),
    )
    .unwrap();
    let project_original = json!({
        "mcpServers": {"same": {"command": "/bin/false"}}
    });
    fs::write(
        &fixture.project_file(),
        serde_json::to_vec(&project_original).unwrap(),
    )
    .unwrap();
    let global_bytes = fs::read(fixture.global_file()).unwrap();
    let project_bytes = fs::read(fixture.project_file()).unwrap();

    let output = fixture.run_command(&["mcp", "remove"], &["same"], None, &[]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        stderr.contains("MCP server \"same\" exists in multiple scopes:"),
        "{stderr}"
    );
    assert!(
        stderr.contains("- Local config (private to you in this project)"),
        "{stderr}"
    );
    assert!(
        stderr.contains("- Project config (shared via .mcp.json)"),
        "{stderr}"
    );
    assert!(
        stderr.contains("- User config (available in all your projects)"),
        "{stderr}"
    );
    assert_eq!(fs::read(fixture.global_file()).unwrap(), global_bytes);
    assert_eq!(fs::read(fixture.project_file()).unwrap(), project_bytes);
}

#[test]
fn mcp_remove_reports_missing_invalid_scope_and_managed_protection() {
    let fixture = Fixture::new();

    let missing = fixture.run_command(&["mcp", "remove"], &["missing"], None, &[]);
    assert!(!missing.status.success());
    assert_eq!(
        String::from_utf8_lossy(&missing.stderr).trim(),
        "No MCP server named \"missing\". Run `claude mcp add` to add one."
    );

    let invalid = fixture.run_command(&["mcp", "remove"], &["missing", "-s", "bogus"], None, &[]);
    assert!(!invalid.status.success());
    assert!(String::from_utf8_lossy(&invalid.stderr)
        .contains("Invalid scope: bogus. Must be one of: local, user, project, dynamic, enterprise, claudeai, managed, agent"));

    let managed = fixture.run_command(&["mcp", "remove"], &["missing", "-s", "managed"], None, &[]);
    assert!(!managed.status.success());
    assert!(
        String::from_utf8_lossy(&managed.stderr)
            .contains("Cannot remove MCP server from scope: managed")
    );
}

#[test]
fn mcp_remove_suggests_close_names_and_lists_unrelated_servers() {
    let fixture = Fixture::new();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "mcpServers": {
                "existing": {"command": "/bin/false"},
                "docs": {"command": "/bin/false"}
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let original = fs::read(fixture.global_file()).unwrap();

    let typo = fixture.run_command(&["mcp", "remove"], &["exiting"], None, &[]);
    assert!(!typo.status.success());
    assert_eq!(
        String::from_utf8_lossy(&typo.stderr).trim(),
        "No MCP server named \"exiting\". Did you mean \"existing\"? Run `claude mcp list` to see all."
    );

    let unrelated = fixture.run_command(&["mcp", "remove"], &["xyz"], None, &[]);
    assert!(!unrelated.status.success());
    assert_eq!(
        String::from_utf8_lossy(&unrelated.stderr).trim(),
        "No MCP server named \"xyz\". Configured servers: docs, existing"
    );
    assert_eq!(fs::read(fixture.global_file()).unwrap(), original);
}

#[test]
fn mcp_remove_matches_cli_argument_error_boundaries() {
    let fixture = Fixture::new();

    let missing_name = fixture.run_command(&["mcp", "remove"], &[], None, &[]);
    assert!(!missing_name.status.success());
    assert_eq!(
        String::from_utf8_lossy(&missing_name.stderr).trim(),
        "error: missing required argument 'name'"
    );

    let missing_scope = fixture.run_command(&["mcp", "remove"], &["missing", "--scope"], None, &[]);
    assert!(!missing_scope.status.success());
    assert_eq!(
        String::from_utf8_lossy(&missing_scope.stderr).trim(),
        "error: option '-s, --scope <scope>' argument missing"
    );

    let unknown_option =
        fixture.run_command(&["mcp", "remove"], &["missing", "--bogus"], None, &[]);
    assert!(!unknown_option.status.success());
    assert_eq!(
        String::from_utf8_lossy(&unknown_option.stderr).trim(),
        "error: unknown option '--bogus'"
    );
}

#[test]
fn mcp_remove_respects_disabled_write_gate() {
    let fixture = Fixture::new();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({"mcpServers": {"probe": {"command": "/bin/false"}}})).unwrap(),
    )
    .unwrap();
    let original = fs::read(fixture.global_file()).unwrap();

    let output = fixture.run_command(
        &["mcp", "remove"],
        &["probe"],
        None,
        &[("COMETIX_WRITE_ENABLED", "0")],
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("configuration writes are disabled by COMETIX_WRITE_ENABLED=0")
    );
    assert_eq!(fs::read(fixture.global_file()).unwrap(), original);
}

#[test]
fn mcp_reset_project_choices_only_clears_current_project_legacy_lists() {
    let fixture = Fixture::new();
    let current_project_key = fixture
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    let other_project_key = fixture
        .root
        .join("other-repo")
        .to_string_lossy()
        .to_string();
    let global = json!({
        "projects": {
            (current_project_key.as_str()): {
                "enabledMcpjsonServers": ["approved"],
                "disabledMcpjsonServers": ["rejected"],
                "enableAllProjectMcpServers": true,
                "keep": {"value": 1}
            },
            (other_project_key.as_str()): {
                "enabledMcpjsonServers": ["other-approved"],
                "disabledMcpjsonServers": ["other-rejected"],
                "keep": "other-project"
            }
        },
        "mcpServers": {"user-server": {"command": "/bin/false"}},
        "enabledMcpjsonServers": ["user-approved"],
        "disabledMcpjsonServers": ["user-rejected"]
    });
    fs::write(fixture.global_file(), serde_json::to_vec(&global).unwrap()).unwrap();
    let project_file = br#"{"mcpServers":{"approved":{"command":"/bin/false"}}}"#;
    fs::write(fixture.project_file(), project_file).unwrap();
    let local_settings_path = fixture.cwd.join(".claude/settings.local.json");
    fs::create_dir_all(local_settings_path.parent().unwrap()).unwrap();
    let local_settings = br#"{"enabledMcpjsonServers":["local-approval"],"disabledMcpjsonServers":["local-rejected"],"enableAllProjectMcpServers":true,"keep":true}"#;
    fs::write(&local_settings_path, local_settings).unwrap();
    let shared_settings_path = fixture.cwd.join(".claude/settings.json");
    let shared_settings = br#"{"enabledMcpjsonServers":["shared-approval"],"disabledMcpjsonServers":["shared-rejected"],"enableAllProjectMcpServers":true,"keep":true}"#;
    fs::write(&shared_settings_path, shared_settings).unwrap();

    let output = fixture.run_command(
        &["mcp", "reset-project-choices"],
        &["ignored-extra"],
        None,
        &[],
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "stdout={stdout}\nstderr={stderr}");
    assert_eq!(
        stdout,
        "Project-scoped (.mcp.json) server approvals and rejections stored for this project have been reset.\nYou will be prompted for approval next time you start Claude Code.\n"
    );
    assert!(stderr.is_empty(), "stderr={stderr}");

    let saved = read_json(&fixture.global_file());
    let current = &saved["projects"][&current_project_key];
    assert!(current.get("enabledMcpjsonServers").is_none());
    assert!(current.get("disabledMcpjsonServers").is_none());
    assert!(current.get("enableAllProjectMcpServers").is_none());
    assert_eq!(current["keep"]["value"], 1);
    assert_eq!(
        saved["projects"][&other_project_key],
        global["projects"][&other_project_key]
    );
    assert_eq!(saved["mcpServers"], global["mcpServers"]);
    assert_eq!(
        saved["enabledMcpjsonServers"],
        global["enabledMcpjsonServers"]
    );
    assert_eq!(
        saved["disabledMcpjsonServers"],
        global["disabledMcpjsonServers"]
    );
    assert_eq!(fs::read(fixture.project_file()).unwrap(), project_file);
    let local_saved = read_json(&local_settings_path);
    assert!(local_saved.get("enabledMcpjsonServers").is_none());
    assert!(local_saved.get("disabledMcpjsonServers").is_none());
    assert!(local_saved.get("enableAllProjectMcpServers").is_none());
    assert_eq!(local_saved["keep"], true);
    assert_eq!(fs::read(shared_settings_path).unwrap(), shared_settings);

    let repeated = fixture.run_command(&["mcp", "reset-project-choices"], &[], None, &[]);
    assert!(repeated.status.success());
    assert_eq!(repeated.stdout, output.stdout);
    assert_eq!(repeated.stderr, output.stderr);
}

#[test]
fn mcp_reset_project_choices_respects_disabled_write_gate_for_both_files() {
    let fixture = Fixture::new();
    let project_key = fixture
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "projects": {
                (project_key.as_str()): {
                    "enabledMcpjsonServers": ["approved"],
                    "disabledMcpjsonServers": ["rejected"]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let local_path = fixture.cwd.join(".claude/settings.local.json");
    fs::create_dir_all(local_path.parent().unwrap()).unwrap();
    fs::write(
        &local_path,
        br#"{"enabledMcpjsonServers":["approved"],"disabledMcpjsonServers":["rejected"],"enableAllProjectMcpServers":true}"#,
    )
    .unwrap();
    let global_before = fs::read(fixture.global_file()).unwrap();
    let local_before = fs::read(&local_path).unwrap();

    let output = fixture.run_command(
        &["mcp", "reset-project-choices"],
        &[],
        None,
        &[("COMETIX_WRITE_ENABLED", "0")],
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("configuration writes are disabled by COMETIX_WRITE_ENABLED=0")
    );
    assert_eq!(fs::read(fixture.global_file()).unwrap(), global_before);
    assert_eq!(fs::read(local_path).unwrap(), local_before);
}

#[test]
fn mcp_reset_project_choices_rejects_malformed_local_settings_without_global_mutation() {
    let fixture = Fixture::new();
    let project_key = fixture
        .repo
        .canonicalize()
        .unwrap()
        .to_string_lossy()
        .to_string();
    fs::write(
        fixture.global_file(),
        serde_json::to_vec(&json!({
            "projects": {
                (project_key.as_str()): {
                    "enabledMcpjsonServers": ["approved"],
                    "disabledMcpjsonServers": ["rejected"]
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();
    let local_path = fixture.cwd.join(".claude/settings.local.json");
    fs::create_dir_all(local_path.parent().unwrap()).unwrap();
    let malformed_local = b"{broken";
    fs::write(&local_path, malformed_local).unwrap();
    let global_before = fs::read(fixture.global_file()).unwrap();

    let output = fixture.run_command(&["mcp", "reset-project-choices"], &[], None, &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Failed to parse"));
    assert_eq!(fs::read(fixture.global_file()).unwrap(), global_before);
    assert_eq!(fs::read(local_path).unwrap(), malformed_local);
}

#[test]
fn mcp_reset_project_choices_reports_empty_projects_and_rejects_options() {
    let fixture = Fixture::new();
    let help = fixture.run_command(&["mcp", "reset-project-choices"], &["--help"], None, &[]);
    assert!(help.status.success());
    assert_eq!(
        String::from_utf8_lossy(&help.stdout),
        "Usage: cometix mcp reset-project-choices [options]\n\nReset all approved and rejected project-scoped (.mcp.json) servers within this\nproject\n\nOptions:\n  -h, --help  Display help for command\n"
    );
    assert!(help.stderr.is_empty());

    let empty = fixture.run_command(&["mcp", "reset-project-choices"], &[], None, &[]);
    assert!(empty.status.success());
    assert_eq!(
        String::from_utf8_lossy(&empty.stdout),
        "Project-scoped (.mcp.json) server approvals and rejections stored for this project have been reset.\n"
    );
    assert!(empty.stderr.is_empty());

    let unknown = fixture.run_command(&["mcp", "reset-project-choices"], &["--bogus"], None, &[]);
    assert!(!unknown.status.success());
    assert_eq!(
        String::from_utf8_lossy(&unknown.stderr).trim(),
        "error: unknown option '--bogus'"
    );
}

#[test]
fn mcp_add_from_claude_desktop_help_matches_official_surface() {
    let fixture = Fixture::new();
    let help = fixture.run_command(&["mcp", "add-from-claude-desktop"], &["--help"], None, &[]);
    assert!(help.status.success());
    let stdout = String::from_utf8_lossy(&help.stdout);
    assert!(stdout.contains("Usage: cometix mcp add-from-claude-desktop [options]"));
    assert!(stdout.contains("Import MCP servers from Claude Desktop (Mac and WSL only)"));
    assert!(stdout.contains("-s, --scope <scope>"));
    assert!(stdout.contains("(default:"));
    assert!(stdout.contains("\"local\")"));
    assert!(help.stderr.is_empty());
}

#[test]
fn mcp_add_from_claude_desktop_rejects_invalid_scope_before_platform_check() {
    let fixture = Fixture::new();
    let output = fixture.run_command(
        &["mcp", "add-from-claude-desktop"],
        &["--scope", "enterprise"],
        None,
        &[],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("is not one of 'local', 'user', 'project'"),
        "stderr={stderr}"
    );

    let missing = fixture.run_command(
        &["mcp", "add-from-claude-desktop"],
        &["-s"],
        None,
        &[],
    );
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("argument missing"));
}

// Native Windows is not a supported Desktop-import platform (only macOS and
// WSL are). The official CLI rejects it before touching any configuration.
#[cfg(target_os = "windows")]
#[test]
fn mcp_add_from_claude_desktop_rejects_native_windows() {
    let fixture = Fixture::new();
    let output = fixture.run_command(&["mcp", "add-from-claude-desktop"], &[], None, &[]);
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    assert_exit(output, false);
    assert!(
        stderr.contains("Unsupported platform - Claude Desktop integration only works on macOS and WSL."),
        "stderr={stderr}"
    );
}
