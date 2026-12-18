from base64 import b64encode
from hashlib import sha256
from http.client import HTTPConnection, HTTPException, HTTPSConnection
import json
import os
from pathlib import Path
import re
import stat
from urllib.parse import urlsplit


MAX_BOARD = 5 * 1024 * 1024
KINDS = ("test", "requirement", "decision", "risk", "finding", "screenshot", "recording")
MEDIA = {"screenshot", "recording"}
DRAFTS = {"validate_review_board", "publish_review_board"}
REMOTE = DRAFTS | {"whoami", "get_request", "list_desks", "review_desk", "review_board_guide", "review_board_diff", "get_review"}
FIELDS = {
    "kind": {"type": "string", "enum": list(KINDS)},
    "text": {"type": "string", "description": "Sanitized observation, decision or caption"},
    "source": {"type": "string", "description": "Short citation, or one PNG/JPEG/WebM/MP4 filename in the private media directory"},
    "revision": {"type": "string", "pattern": "^[a-fA-F0-9]{1,40}$"},
    "criterion": {"type": "string"},
}
LOCAL = [
    {"name": "capture_review_evidence",
     "description": "Remember one selected citation locally during work. No network. Use its returned evidence object unchanged in a page. Never capture Conversation transcripts, credentials or entire logs. Media must remain unchanged until submission.",
     "annotations": {"readOnlyHint": False, "destructiveHint": False, "openWorldHint": False},
     "inputSchema": {"type": "object", "properties": FIELDS, "required": ["kind", "text", "source"], "additionalProperties": False}},
    {"name": "list_review_evidence",
     "description": "List local citations and captions for this private directory, without media bytes. Include only explicitly selected entries in a board.",
     "annotations": {"readOnlyHint": True, "openWorldHint": False},
     "inputSchema": {"type": "object", "properties": {}, "additionalProperties": False}},
]


def encode(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"), sort_keys=True).encode()


def content(value, error=False):
    return {"isError": error, "content": [{"type": "text", "text": json.dumps(value)}]}


def validate(item):
    if (not isinstance(item, dict) or item.keys() - FIELDS.keys()
            or not {"kind", "text", "source"} <= item.keys()
            or any(not isinstance(value, str) or not value.strip() or len(value.encode()) > 16384
                   for value in item.values()) or item["kind"] not in KINDS
            or "revision" in item and not re.fullmatch(r"[a-fA-F0-9]{1,40}", item["revision"])):
        raise ValueError("Provide one citation with a kind, caption, source and optional revision and criterion")


def image_type(kind, payload):
    if kind == "screenshot":
        if payload.startswith(b"\x89PNG\r\n\x1a\n"):
            return "image/png"
        if payload.startswith(b"\xff\xd8\xff"):
            return "image/jpeg"
    if kind == "recording":
        if payload.startswith(b"\x1aE\xdf\xa3"):
            return "video/webm"
        if payload[4:8] == b"ftyp":
            return "video/mp4"
    raise ValueError("Expected a PNG or JPEG screenshot, or WebM or MP4 recording")


class Boards:
    def __init__(self, directory):
        self.endpoint = urlsplit(os.environ.get("SEINTJE_MCP_URL", ""))
        self.token = os.environ.get("SEINTJE_MCP_TOKEN")
        url = self.endpoint
        loopback = url.hostname in {"localhost", "127.0.0.1", "::1"}
        if (not url.hostname or url.username is not None or url.query or url.fragment
                or url.path != "/v1/mcp" or not self.token
                or not (url.scheme == "https" or loopback and url.scheme == "http")):
            raise ValueError("Set SEINTJE_MCP_URL to the HTTPS /v1/mcp endpoint and SEINTJE_MCP_TOKEN to a personal agent key")
        self.directory = os.open(directory, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
        mode = os.fstat(self.directory)
        if mode.st_uid != os.getuid() or mode.st_mode & 0o077:
            os.close(self.directory)
            raise ValueError("Use a dedicated private directory owned by you (mode 0700)")

    def read(self, name, limit):
        if not name or Path(name).name != name or "\\" in name or name in (".", ".."):
            raise ValueError("Use only a filename from the private media directory")
        fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=self.directory)
        with os.fdopen(fd, "rb") as stream:
            mode = os.fstat(fd)
            if not stat.S_ISREG(mode.st_mode) or mode.st_nlink != 1 or mode.st_uid != os.getuid():
                raise ValueError("Select a regular file owned by you, not a link")
            data = stream.read(limit + 1)
            if len(data) > limit:
                raise ValueError("Evidence too large; crop or shorten the media")
            return data

    def resolve(self, item):
        validate(item)
        citation = dict(item)
        if item["kind"] in MEDIA:
            data = self.read(item["source"], MAX_BOARD * 3 // 4)
            mime = image_type(item["kind"], data)
            citation["source"] = f"data:{mime};base64," + b64encode(data).decode("ascii")
        return citation, sha256(encode(citation)).hexdigest()

    def capture(self, item):
        _, digest = self.resolve(item)
        path = f".review-{digest}.json"
        try:
            fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600, dir_fd=self.directory)
        except FileExistsError:
            if self.read(path, 512 * 1024) != encode(item):
                raise ValueError("Conflicting local capture")
        else:
            with os.fdopen(fd, "wb") as stream:
                stream.write(encode(item))
        return {**item, "source": f"capture:{digest}"}

    def listing(self):
        for name in sorted(os.listdir(self.directory)):
            match = re.fullmatch(r"\.review-([0-9a-f]{64})\.json", name)
            if match:
                item = json.loads(self.read(name, 512 * 1024))
                validate(item)
                yield {"source": item["source"], "evidence": {**item, "source": f"capture:{match[1]}"}}

    def expand(self, draft):
        if draft.keys() - {"topic", "pr_id", "head_sha", "replace_publication", "board"}:
            raise ValueError("Unexpected board arguments")
        remaining = MAX_BOARD
        for page in draft["board"]["pages"]:
            for i, citation in enumerate(page["evidence"]):
                validate(citation)
                match = re.fullmatch(r"capture:([0-9a-f]{64})", citation["source"])
                if match is None:
                    if citation["kind"] in MEDIA or citation["source"].startswith("capture:"):
                        raise ValueError("Select a captured evidence object, not inline media or a path")
                    continue
                item = json.loads(self.read(f".review-{match[1]}.json", 512 * 1024))
                expanded, digest = self.resolve(item)
                if match[1] != digest or citation != {**item, "source": f"capture:{digest}"}:
                    raise ValueError("Evidence changed since capture; inspect and capture again")
                remaining -= len(expanded["source"])
                if remaining < 0:
                    raise ValueError("Selected evidence exceeds the board limit")
                page["evidence"][i] = expanded
        if len(encode(draft["board"])) > MAX_BOARD:
            raise ValueError("The complete board must fit in 5 MiB")

    def remote(self, method, params):
        url = self.endpoint
        connect = HTTPSConnection if url.scheme == "https" else HTTPConnection
        conn = connect(url.hostname, port=url.port, timeout=60)
        try:
            conn.request("POST", url.path, encode({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}),
                         {"Content-Type": "application/json", "Accept": "application/json, text/event-stream",
                          "Authorization": f"Bearer {self.token}"})
            response = conn.getresponse()
            if response.status != 200:
                raise ValueError(f"SEINTJE returned HTTP {response.status}. Check Agent access before retrying")
            result = json.loads(response.read(4 * 1024 * 1024))
            if result.get("id") != 1 or not isinstance(result.get("result"), dict):
                raise ValueError("SEINTJE did not confirm the call. Check access and approval history before retrying")
            return result["result"]
        finally:
            conn.close()

    def dispatch(self, method, params):
        try:
            if method == "tools/list":
                tools = self.remote(method, {})["tools"]
                selected = [tool for tool in tools if tool["name"] in REMOTE]
                for tool in selected:
                    if tool["name"] in DRAFTS:
                        tool["description"] += " In DROSTJE, put exact capture_review_evidence results in evidence. Only referenced captures are expanded and sent to SEINTJE, including during validation."
                return {"tools": LOCAL + selected}
            name = params.get("name")
            args = params.get("arguments", {})
            if not isinstance(args, dict) or not isinstance(name, str):
                raise ValueError("Expected a tool name and argument object")
            if name == "capture_review_evidence":
                return content(self.capture(args))
            if name == "list_review_evidence" and not args:
                return content(list(self.listing()))
            if name not in REMOTE:
                raise ValueError("Unknown review tool")
            if name in DRAFTS:
                self.expand(args)
            return self.remote(method, {"name": name, "arguments": args})
        except (ValueError, KeyError, TypeError, OSError, HTTPException) as exc:
            if method == "tools/list":
                raise ValueError("Check SEINTJE MCP configuration and Agent access") from exc
            if type(exc) is ValueError:
                return content(str(exc), True)
            return content("Cannot confirm this operation. Check the selected file, arguments and Agent access. Never automatically repeat a publication.", True)
