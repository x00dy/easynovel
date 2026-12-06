"""Loopback authentication and prompt token counting for MLX-LM 0.32.2."""
import functools
import hmac
import json
import os

from mlx_lm import server


AUTHORIZATION = "Bearer " + os.environ.pop("EASYNOVEL_MLX_TOKEN")


class Handler(server.APIHandler):
    def authorized(self):
        supplied = self.headers.get("Authorization", "").encode()
        if not hmac.compare_digest(supplied, AUTHORIZATION.encode()):
            self.send_error(401)
            return False
        return True

    def do_GET(self):
        if not self.authorized():
            return
        if self.path == "/health" and self.response_generator.model_provider.tokenizer is None:
            self.send_error(503)
            return
        super().do_GET()

    def do_POST(self):
        if not self.authorized():
            return
        if self.path != "/api/extra/tokencount":
            super().do_POST()
            return
        tokenizer = self.response_generator.model_provider.tokenizer
        if tokenizer is None:
            self.send_error(503)
            return
        try:
            payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            messages = payload["messages"]
            if tokenizer.has_chat_template:
                tokens = tokenizer.apply_chat_template(
                    messages, tokenize=True, add_generation_prompt=True,
                    enable_thinking=False, enable_thoughts=False,
                )
            else:
                tokens = tokenizer.encode(server.convert_chat(messages, None))
        except (KeyError, TypeError, ValueError):
            self.send_error(400)
            return
        result = json.dumps({"value": len(tokens)}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(result)))
        self.end_headers()
        self.wfile.write(result)


server._run_http_server = functools.partial(server._run_http_server, handler_class=Handler)
server.main()
