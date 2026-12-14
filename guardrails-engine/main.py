import argparse
import os
import uvicorn
from guardrails_engine.utils.logger import logger


def main():
    parser = argparse.ArgumentParser(description="Nefertiti Guardrails Engine API Server")
    parser.add_argument("--host", default=os.getenv("GUARDRAILS_HOST", "0.0.0.0"))
    parser.add_argument("--port", type=int, default=int(os.getenv("GUARDRAILS_PORT", "8000")))
    parser.add_argument("--config-dir", default=os.getenv("GUARDRAILS_CONFIG_DIR", ""))
    args, _ = parser.parse_known_args()

    if args.config_dir:
        os.environ["GUARDRAILS_CONFIG_DIR"] = args.config_dir

    # Import app object directly so frozen binaries (PyInstaller/Nuitka) do not rely on string imports.
    from guardrails_engine.api import app

    logger.info(f"Starting Nefertiti Guardrails Engine API Server on {args.host}:{args.port}...")
    uvicorn.run(app, host=args.host, port=args.port, reload=False)


if __name__ == "__main__":
    main()
