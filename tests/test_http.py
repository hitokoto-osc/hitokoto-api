"""HTTP compatibility against the original response snapshots and fixture bytes."""

import gzip
import json
import shutil
import uuid

from support import FIXTURES, OLD, ApiTest, read


def shape(value):
    if isinstance(value, dict):
        return {key: shape(item) for key, item in value.items()}
    if isinstance(value, list):
        return list(map(shape, value))
    return {int: "<number>", float: "<number>", str: "<string>", bool: "<boolean>"}.get(
        type(value)
    )


class Http(ApiTest):
    def setUp(self):
        super().setUp()
        self.start()

    def test_snapshots(self):
        for path, expected in read(FIXTURES / "responses.json").items():
            with self.subTest(path=path):
                _, headers, raw = self.request(path, expected["status"])
                self.assertEqual(headers["Content-Type"], expected["type"])
                if isinstance(expected["body"], str):
                    charset = expected["type"].split("charset=")[1]
                    self.assertEqual(raw, expected["body"].encode(charset))
                    continue
                body = json.loads(raw)
                if path == "/status":
                    self.assertEqual(body["server_id"], "sh-01-X23Hwoc")
                    self.assertEqual(body["website"], "https://hitokoto.cn")
                    self.assertEqual(body["name"], "hitokoto")
                    counts = body.pop("requests")
                    self.assertIsInstance(counts["hosts"], dict)
                    self.assertIsInstance(counts["all"]["total"], int)
                    for key in ["past_minute", "past_hour", "past_day"]:
                        self.assertIn(key, counts["all"])
                    hitokoto = body["server_status"]["hitokoto"]
                    body = shape(body)
                    body["server_status"]["hitokoto"] = hitokoto
                elif "ts" in expected["body"]:
                    body["ts"] = shape(body["ts"])
                self.assertEqual(body, expected["body"])

    def test_parameters_and_methods(self):
        k = read(OLD / "sentences/k.json")[0]
        for query in [
            "c=zzz&c=k",
            "c=%zz&c=%E4%B8&c=%&c=k",
            "c=k&min_length=-5",
            "c=k&encode=unknown",
            "c=k&encode=js&encode=text",
            "c=&c=k&min_length=20px&min_length=50&max_length=0x15",
            "c=k&min_length=&max_length=",
        ]:
            with self.subTest(query=query):
                self.assertEqual(self.get("/?" + query), k)
        self.assertEqual(self.get("/?c=k", method="POST"), k)
        self.assertEqual(self.request("/?c=k", method="HEAD")[2], b"")
        self.assertEqual(
            self.request("/?%63=%6B&encode=text")[2], k["hitokoto"].encode()
        )
        d30 = next(r for r in read(OLD / "sentences/d.json") if r["length"] == 30)
        self.assertEqual(self.get("/?c=d&min_length=30&max_length=30"), d30)
        for _ in range(10):
            self.assertLessEqual(self.get("/?max_length=2000")["length"], 30)
        for query, part in [
            ("select=%22&select=x", b'querySelector("\\",x")'),
            ("select=%E2%80%A8&callback=cb", b"\\u2028"),
            ("select=%F0%9F%90%B1&charset=GBK", b'querySelector("?")'),
        ]:
            self.assertIn(part, self.request("/?c=k&encode=js&" + query)[2])

    def test_typed_jsonp_and_charset(self):
        for path, code in [("/ping?", 200), ("/status?", 200), ("/?c=zzz&", 400)]:
            _, headers, raw = self.request(path + "callback=cb&charset=gbk", code)
            self.assertEqual(headers["Content-Type"], "text/javascript; charset=gbk")
            self.assertTrue(raw.startswith(b";cb({") and raw.endswith(b"});"))
            payload = json.loads(raw[4:-2].decode("gbk"))
            if path.startswith("/status"):
                self.assertNotIn("coverage", payload["requests"])
            else:
                self.assertEqual(payload["status"], code)
                self.assertEqual(payload["data"], {} if code == 200 else [])

    def test_headers(self):
        expected = {
            "content-security-policy": (
                "default-src 'self';base-uri 'self';font-src 'self' https: data:;"
                "form-action 'self';frame-ancestors 'self';img-src 'self' data:;"
                "object-src 'none';script-src 'self';script-src-attr 'none';"
                "style-src 'self' https: 'unsafe-inline';upgrade-insecure-requests"
            ),
            "cross-origin-opener-policy": "same-origin",
            "cross-origin-resource-policy": "cross-origin",
            "origin-agent-cluster": "?1",
            "referrer-policy": "no-referrer",
            "strict-transport-security": "max-age=31536000; includeSubDomains",
            "x-content-type-options": "nosniff",
            "x-dns-prefetch-control": "off",
            "x-download-options": "noopen",
            "x-frame-options": "SAMEORIGIN",
            "x-permitted-cross-domain-policies": "none",
            "x-xss-protection": "0",
            "x-request-id": "offline-1",
            "access-control-allow-origin": "*",
            "x-server-id": "sh-01-X23Hwoc",
            "access-control-expose-headers": "X-Request-Id, X-Server-Id",
        }
        for path, code in [
            ("/", 200),
            ("/status", 200),
            ("/?c=zzz", 400),
            ("/nope", 404),
        ]:
            _, headers, _ = self.request(
                path, code, headers={
                    "Origin": "https://example.org",
                    "X-Request-Id": "offline-1",
                    "X-Server-Id": "spoofed",
                }
            )
            for key, value in expected.items():
                self.assertEqual(headers[key], value, key)
            for key in ["cross-origin-embedder-policy", "x-powered-by", "expect-ct"]:
                self.assertNotIn(key, headers)

    def test_preflight_and_plain_options(self):
        _, headers, raw = self.request(
            "/",
            204,
            method="OPTIONS",
            headers={
                "Origin": "https://example.org",
                "Access-Control-Request-Method": "POST",
                "Access-Control-Request-Headers": "X-Test",
            },
        )
        self.assertEqual(raw, b"")
        self.assertEqual(
            headers["access-control-allow-methods"], "GET,HEAD,PUT,POST,DELETE,PATCH"
        )
        self.assertEqual(headers["access-control-allow-headers"], "X-Test")
        self.assertEqual(headers["x-server-id"], "sh-01-X23Hwoc")
        self.assertEqual(uuid.UUID(headers["x-request-id"]).version, 4)
        _, headers, raw = self.request(
            "/?c=k", method="OPTIONS", headers={"X-Request-Id": ""}
        )
        self.assertEqual(json.loads(raw)["id"], 4850)
        self.assertEqual(uuid.UUID(headers["x-request-id"]).version, 4)
        self.assertNotIn("access-control-allow-methods", headers)

    def test_invalid_bodies_before_cors(self):
        for payload in [b"123", b"{"]:
            _, headers, raw = self.request(
                "/",
                400,
                method="POST",
                headers={"Content-Type": "application/json"},
                body=payload,
            )
            self.assertNotIn("access-control-allow-origin", headers)
            self.assertEqual(headers["x-server-id"], "sh-01-X23Hwoc")
            self.assertIn("x-request-id", headers)
            if payload == b"123":
                self.assertEqual(
                    json.loads(raw),
                    {
                        "status": 400,
                        "body": "123",
                        "name": "SyntaxError",
                        "message": "invalid JSON, only supports object and array",
                    },
                )

    def test_streamed_and_declared_limits(self):
        limit = 10 * 1024 * 1024
        form = {"Content-Type": "application/x-www-form-urlencoded"}
        # Iterable bodies use chunked transfer. A declared overflow needs no payload.
        self.assertEqual(
            self.get(
                "/?c=k",
                method="PATCH",
                headers=form,
                body=iter([b"x=", b"a" * (limit - 2)]),
            )["id"],
            4850,
        )
        for method, headers, data in [
            ("PATCH", form, iter([b"x=", b"a" * (limit - 1)])),
            (
                "PUT",
                {"Content-Type": "application/json", "Content-Length": str(limit + 1)},
                None,
            ),
        ]:
            _, headers, raw = self.request(
                "/?c=k", 413, method=method, headers=headers, body=data
            )
            self.assertEqual(headers["x-server-id"], "sh-01-X23Hwoc")
            self.assertEqual(json.loads(raw)["limit"], limit)
            self.assertEqual(json.loads(raw)["type"], "entity.too.large")
            self.assertIn("x-request-id", headers)
            self.assertEqual(headers["x-content-type-options"], "nosniff")
            self.assertNotIn("access-control-allow-origin", headers)


class Compression(ApiTest):
    def test_boundary_and_stored_lengths(self):
        bundle = shutil.copytree(OLD, self.root / "source")
        file = bundle / "sentences/k.json"
        row = read(file)[0]
        rows = [
            dict(row, id=row["id"] + i, length=20 + i, hitokoto="a" * (2047 + i))
            for i in range(2)
        ]
        file.write_text(json.dumps(rows))
        config = self.root / "custom.yml"
        headers = {"Accept-Encoding": "gzip"}
        for enabled in [True, False]:
            config.write_text(
                json.dumps({"server": {"port": 0, "compress_body": enabled}})
            )
            self.start("-c", config, SENTENCES__LOCAL_DIR=bundle)
            for i, query in enumerate(["max_length=20", "min_length=21"]):
                _, h, data = self.request("/?c=k&encode=text&" + query, headers=headers)
                compressed = enabled and i == 1
                self.assertEqual(h["content-encoding"], "gzip" if compressed else None)
                self.assertEqual(
                    gzip.decompress(data) if compressed else data,
                    rows[i]["hitokoto"].encode(),
                )
            self.assertNotIn(
                "content-encoding", self.request("/?c=k", headers=headers)[1]
            )
            self.stop()
