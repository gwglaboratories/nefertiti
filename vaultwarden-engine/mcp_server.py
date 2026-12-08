#!/usr/bin/env python3
"""
Vaultwarden MCP Server for Hermes AI Agent
Exposes Model Context Protocol (MCP) tools for preapproved project credential access.
"""

import os
import sys
import json
import requests
from typing import Dict, Any, List, Optional

VAULTWARDEN_URL = os.environ.get("VAULTWARDEN_URL", "http://localhost:8085")
VAULTWARDEN_TOKEN = os.environ.get("VAULTWARDEN_TOKEN", "")

def format_mcp_response(tool_use_id: str, content: Any) -> Dict[str, Any]:
    return {
        "jsonrpc": "2.0",
        "result": {
            "content": [
                {
                    "type": "text",
                    "text": json.dumps(content, indent=2) if isinstance(content, (dict, list)) else str(content)
                }
            ]
        }
    }

_cached_token: Optional[str] = None

import time

CACHE_FILE = "/tmp/vaultwarden_system_token.json"

def get_vault_token() -> str:
    global _cached_token
    env_token = os.environ.get("VAULTWARDEN_TOKEN", "")
    if env_token:
        return env_token
    if _cached_token:
        return _cached_token

    # 1. Check file cache
    if os.path.exists(CACHE_FILE):
        try:
            with open(CACHE_FILE, "r") as f:
                data = json.load(f)
                if data.get("expires_at", 0) > time.time() + 60:
                    _cached_token = data.get("access_token", "")
                    if _cached_token:
                        return _cached_token
        except Exception:
            pass

    # 2. Login to Vaultwarden if cache miss or expired
    try:
        resp = requests.post(
            f"{VAULTWARDEN_URL}/identity/connect/token",
            headers={
                "Content-Type": "application/x-www-form-urlencoded",
                "Bitwarden-Client-Version": "2026.6.0"
            },
            data="grant_type=password&username=system@nefertiti.local&password=dGVzdHBhc3N3b3Jk&scope=api%20offline_access&client_id=web&device_identifier=11111111-2222-3333-4444-555555555555&device_name=mcp-server&device_type=14",
            timeout=5
        )
        if resp.status_code == 200:
            _cached_token = resp.json().get("access_token", "")
            if _cached_token:
                try:
                    with open(CACHE_FILE, "w") as f:
                        json.dump({"access_token": _cached_token, "expires_at": time.time() + 5400}, f)
                except Exception:
                    pass
            return _cached_token
        elif resp.status_code == 429:
            sys.stderr.write("Vaultwarden rate-limited login attempt (HTTP 429). Falling back to cached token.\n")
            if os.path.exists(CACHE_FILE):
                try:
                    with open(CACHE_FILE, "r") as f:
                        data = json.load(f)
                        _cached_token = data.get("access_token", "")
                        return _cached_token
                except Exception:
                    pass
    except Exception as e:
        sys.stderr.write(f"Vaultwarden auto-login failed: {e}\n")
    return ""

def get_vault_ciphers() -> List[Dict[str, Any]]:
    """Fetch ciphers from Vaultwarden local API."""
    try:
        token = get_vault_token()
        headers = {}
        if token:
            headers["Authorization"] = f"Bearer {token}"
        resp = requests.get(f"{VAULTWARDEN_URL}/api/ciphers", headers=headers, timeout=5)
        if resp.status_code == 200:
            data = resp.json()
            return data.get("data", [])
        return []
    except Exception as e:
        sys.stderr.write(f"Vaultwarden connection error: {e}\n")
        return []

def get_vault_folders() -> List[Dict[str, Any]]:
    """Fetch folders (Projects) from Vaultwarden local API."""
    try:
        token = get_vault_token()
        headers = {}
        if token:
            headers["Authorization"] = f"Bearer {token}"
        resp = requests.get(f"{VAULTWARDEN_URL}/api/folders", headers=headers, timeout=5)
        if resp.status_code == 200:
            data = resp.json()
            return data.get("data", [])
        return []
    except Exception as e:
        sys.stderr.write(f"Vaultwarden folder fetch error: {e}\n")
        return []

def tool_list_preapproved_project_credentials(project_name: str) -> List[Dict[str, Any]]:
    """List credential titles and types belonging to a preapproved project."""
    folders = get_vault_folders()
    target_folder = next((f for f in folders if f.get("name", "").lower() == project_name.lower()), None)
    
    if not target_folder:
        return [{"status": "error", "message": f"Project folder '{project_name}' not found in vault."}]
    
    folder_id = target_folder.get("id")
    ciphers = get_vault_ciphers()
    project_ciphers = [c for c in ciphers if c.get("folderId") == folder_id]

    results = []
    for c in project_ciphers:
        login_info = c.get("login", {})
        fields = {f.get("name"): f.get("value") for f in c.get("fields", []) if f.get("name")}
        results.append({
            "id": c.get("id"),
            "title": c.get("name"),
            "type": "site_login" if login_info.get("username") else "api_key",
            "username": login_info.get("username"),
            "website_url": login_info.get("uris", [{}])[0].get("uri") if login_info.get("uris") else None,
            "has_api_key": bool(fields.get("api_key")),
            "has_secret_key": bool(fields.get("secret_key")),
            "notes": c.get("notes"),
        })

    return results

def tool_get_credential_secret(credential_id: str, project_name: str) -> Dict[str, Any]:
    """Retrieve secret (password or API key) ONLY if cipher belongs to preapproved project."""
    folders = get_vault_folders()
    target_folder = next((f for f in folders if f.get("name", "").lower() == project_name.lower()), None)
    
    if not target_folder:
        return {"error": f"Access denied. Project folder '{project_name}' not found or not preapproved."}
    
    folder_id = target_folder.get("id")
    ciphers = get_vault_ciphers()
    cipher = next((c for c in ciphers if c.get("id") == credential_id), None)

    if not cipher:
        return {"error": f"Credential ID '{credential_id}' not found."}
    
    if cipher.get("folderId") != folder_id:
        return {"error": f"Access denied. Credential '{cipher.get('name')}' is not preapproved under project '{project_name}'."}

    login_info = cipher.get("login", {})
    fields_dict = {f.get("name"): f.get("value") for f in cipher.get("fields", []) if f.get("name")}
    api_key_val = fields_dict.get("api_key") or login_info.get("password")
    secret_key_val = fields_dict.get("secret_key")

    return {
        "status": "success",
        "id": cipher.get("id"),
        "title": cipher.get("name"),
        "username": login_info.get("username"),
        "password": login_info.get("password"),
        "api_key": api_key_val,
        "secret_key": secret_key_val,
        "custom_fields": fields_dict,
        "notes": cipher.get("notes"),
    }

def tool_add_project_credential(
    project_name: str,
    title: str,
    username: Optional[str] = None,
    password: Optional[str] = None,
    website_url: Optional[str] = None,
    api_key: Optional[str] = None,
    secret_key: Optional[str] = None,
    notes: Optional[str] = None,
    custom_fields: Optional[Dict[str, str]] = None
) -> Dict[str, Any]:
    """Create or update a credential under a specific project folder in Vaultwarden."""
    try:
        token = get_vault_token()
        if not token:
            return {"status": "error", "message": "Failed to authenticate with Vaultwarden."}

        headers = {
            "Authorization": f"Bearer {token}",
            "Content-Type": "application/json"
        }

        # 1. Resolve or create project folder
        folders = get_vault_folders()
        target_folder = next((f for f in folders if f.get("name", "").lower() == project_name.lower()), None)
        folder_id = None

        if target_folder:
            folder_id = target_folder.get("id")
        else:
            folder_resp = requests.post(
                f"{VAULTWARDEN_URL}/api/folders",
                headers=headers,
                json={"name": project_name},
                timeout=5
            )
            if folder_resp.status_code in (200, 201):
                folder_id = folder_resp.json().get("id")

        # 2. Build custom fields array and resolve project owner_user_id
        owner_user_id = None
        if folder_id:
            all_ciphers = get_vault_ciphers()
            for c in all_ciphers:
                if c.get("folderId") == folder_id:
                    for f in c.get("fields", []):
                        if f.get("name") == "_owner_user_id" and f.get("value"):
                            owner_user_id = f.get("value")
                            break
                if owner_user_id:
                    break

        fields = []
        if owner_user_id:
            fields.append({"name": "_owner_user_id", "value": owner_user_id, "type": 0})
        if api_key:
            fields.append({"name": "api_key", "value": api_key, "type": 0})
        if secret_key:
            fields.append({"name": "secret_key", "value": secret_key, "type": 0})
        if custom_fields and isinstance(custom_fields, dict):
            for k, v in custom_fields.items():
                if str(k) != "_owner_user_id":
                    fields.append({"name": str(k), "value": str(v), "type": 0})

        # 3. Construct cipher JSON
        cipher_req = {
            "type": 1,
            "name": title,
            "notes": notes or "",
            "folderId": folder_id,
            "login": {
                "username": username or "",
                "password": password or "",
                "uris": [{"uri": website_url}] if website_url else []
            },
            "fields": fields
        }

        # 4. Post cipher to Vaultwarden
        resp = requests.post(
            f"{VAULTWARDEN_URL}/api/ciphers",
            headers=headers,
            json=cipher_req,
            timeout=5
        )

        if resp.status_code in (200, 201):
            created_cipher = resp.json()
            return {
                "status": "success",
                "message": f"Credential '{title}' successfully added to project '{project_name}'.",
                "id": created_cipher.get("id"),
                "title": title,
                "project_name": project_name
            }
        else:
            return {
                "status": "error",
                "message": f"Vaultwarden cipher creation failed with HTTP {resp.status_code}: {resp.text}"
            }

    except Exception as e:
        sys.stderr.write(f"Vaultwarden credential creation error: {e}\n")
        return {"status": "error", "message": str(e)}

def handle_rpc_request(req: Dict[str, Any]):
    method = req.get("method")
    req_id = req.get("id")

    if method == "initialize":
        return {
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "vaultwarden-mcp-server",
                    "version": "1.0.0"
                }
            }
        }

    if method == "notifications/initialized":
        return None

    if method == "tools/list":
        return {
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "tools": [
                    {
                        "name": "list_preapproved_project_credentials",
                        "description": "List credentials (titles & usernames) preapproved under a specific Project name.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "project_name": {"type": "string", "description": "The exact name of the preapproved project."}
                            },
                            "required": ["project_name"]
                        }
                    },
                    {
                        "name": "get_credential_secret",
                        "description": "Retrieve secret password or API key for a preapproved project credential.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "credential_id": {"type": "string", "description": "Vaultwarden cipher ID."},
                                "project_name": {"type": "string", "description": "The exact name of the preapproved project."}
                            },
                            "required": ["credential_id", "project_name"]
                        }
                    },
                    {
                        "name": "add_project_credential",
                        "description": "Add or store a new credential (password, API key, or secret) into a Vaultwarden project folder.",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "project_name": {"type": "string", "description": "The target project folder name."},
                                "title": {"type": "string", "description": "Title or name for the credential."},
                                "username": {"type": "string", "description": "Username or login handle (optional)."},
                                "password": {"type": "string", "description": "Password string (optional)."},
                                "website_url": {"type": "string", "description": "Website or service URL (optional)."},
                                "api_key": {"type": "string", "description": "API key string (optional)."},
                                "secret_key": {"type": "string", "description": "Secret key string (optional)."},
                                "notes": {"type": "string", "description": "Additional notes or description (optional)."},
                                "custom_fields": {"type": "object", "description": "Key-value mapping of additional metadata (optional)."}
                            },
                            "required": ["project_name", "title"]
                        }
                    }
                ]
            }
        }

    if method == "tools/call":
        params = req.get("params", {})
        tool_name = params.get("name", "")
        args = params.get("arguments", {})

        if tool_name in ("list_preapproved_project_credentials", "tool_list_preapproved_project_credentials", "vaultwarden__list_preapproved_project_credentials"):
            res = tool_list_preapproved_project_credentials(args.get("project_name", ""))
            return {"jsonrpc": "2.0", "id": req_id, "result": {"content": [{"type": "text", "text": json.dumps(res)}]}}

        if tool_name in ("get_credential_secret", "tool_get_credential_secret", "vaultwarden__get_credential_secret"):
            res = tool_get_credential_secret(args.get("credential_id", ""), args.get("project_name", ""))
            return {"jsonrpc": "2.0", "id": req_id, "result": {"content": [{"type": "text", "text": json.dumps(res)}]}}

        if tool_name in ("add_project_credential", "tool_add_project_credential", "vaultwarden__add_project_credential"):
            res = tool_add_project_credential(
                project_name=args.get("project_name", ""),
                title=args.get("title", ""),
                username=args.get("username"),
                password=args.get("password"),
                website_url=args.get("website_url"),
                api_key=args.get("api_key"),
                secret_key=args.get("secret_key"),
                notes=args.get("notes"),
                custom_fields=args.get("custom_fields")
            )
            return {"jsonrpc": "2.0", "id": req_id, "result": {"content": [{"type": "text", "text": json.dumps(res)}]}}

    return {"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": "Method not found"}}

def main():
    """Stdio JSON-RPC loop for MCP protocol."""
    sys.stderr.write("Vaultwarden MCP Server started.\n")
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
            resp = handle_rpc_request(req)
            if resp is not None:
                sys.stdout.write(json.dumps(resp) + "\n")
                sys.stdout.flush()
        except Exception as e:
            sys.stderr.write(f"RPC Error: {e}\n")

if __name__ == "__main__":
    main()
