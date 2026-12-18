import json
import sys
from uuid import UUID


RUN = {"run_id": {"type": "string", "format": "uuid"}}
FIELDS = {
    "run_list": {},
    "run_metrics": {},
    "run_summary": RUN,
    "run_events": {
        **RUN,
        "after": {"type": "integer", "minimum": 0, "default": 0},
        "limit": {"type": "integer", "minimum": 1, "default": 32},
    },
}


def catalog():
    return [{
        "name": name,
        "annotations": {"readOnlyHint": True},
        "inputSchema": {
            "type": "object", "properties": fields, "additionalProperties": False,
            "required": [key for key in fields if "default" not in fields[key]],
        },
    } for name, fields in FIELDS.items()]


def call(params):
    name = params.get("name")
    if not isinstance(name, str) or name not in FIELDS:
        raise ValueError("Unknown tool")
    fields = FIELDS[name]
    args = params.get("arguments", {})
    if not isinstance(args, dict) or args.keys() - fields.keys():
        raise ValueError("Unexpected tool arguments")
    for key, spec in fields.items():
        if key == "run_id":
            value = args.get(key)
            if not isinstance(value, str) or str(UUID(value)) != value.lower():
                raise ValueError("run_id must be a UUID")
        else:
            value = args.setdefault(key, spec["default"])
            if type(value) is not int or value < spec["minimum"]:
                raise ValueError(f"Invalid {key}")
    from evidence import query

    try:
        text = json.dumps(query(name, args))
    except ValueError as exc:
        return {"isError": True, "content": [{"type": "text", "text": str(exc)}]}
    return {"content": [{"type": "text", "text": text}]}


def error(request_id, code, message):
    return {"jsonrpc": "2.0", "id": request_id, "error": {"code": code, "message": message}}


class Session:
    def __init__(self, boards=None):
        self.phase = "new"
        self.boards = boards

    def handle(self, request):
        if (not isinstance(request, dict) or request.get("jsonrpc") != "2.0"
                or not isinstance(request.get("method"), str)):
            return error(None, -32600, "Invalid request")
        method = request["method"]
        if "id" not in request:
            if method == "notifications/initialized" and self.phase == "initializing":
                self.phase = "ready"
            return None
        rid = request["id"]
        if type(rid) not in (str, int):
            return error(None, -32600, "Invalid request ID")
        params = request.get("params", {})
        if not isinstance(params, dict):
            return error(rid, -32602, "Expected object params")
        if method == "ping":
            result = {}
        elif method == "initialize" and self.phase == "new":
            result = {"protocolVersion": "2025-03-26", "capabilities": {"tools": {}},
                      "serverInfo": {"name": "review-board" if self.boards else "feedback", "version": "1"}}
            self.phase = "initializing"
        elif self.phase != "ready":
            return error(rid, -32002, "Handshake incomplete")
        elif method in ("tools/list", "tools/call"):
            try:
                if self.boards:
                    result = self.boards.dispatch(method, params)
                else:
                    result = {"tools": catalog()} if method == "tools/list" else call(params)
            except ValueError as exc:
                return error(rid, -32602, str(exc))
            except Exception:
                return error(rid, -32603, "Evidence query unavailable")
        else:
            return error(rid, -32601, "Method not found")
        return {"jsonrpc": "2.0", "id": rid, "result": result}


def main():
    if len(sys.argv) == 3 and sys.argv[1] == "--review-board":
        from review_board import Boards
        session = Session(Boards(sys.argv[2]))
    elif len(sys.argv) == 1:
        session = Session()
    else:
        sys.exit("Usage: mcp_server.py [--review-board PRIVATE_MEDIA_DIRECTORY]")
    for line in sys.stdin.buffer:
        try:
            request = json.loads(line.decode("utf-8"))
        except (ValueError, RecursionError):
            response = error(None, -32700, "Parse error")
        else:
            response = session.handle(request)
        if response is not None:
            print(json.dumps(response), flush=True)


if __name__ == "__main__":
    main()
