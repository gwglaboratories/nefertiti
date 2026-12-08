import uvicorn
from guardrails_engine.utils.logger import logger


def main():
    logger.info("Starting Nefertiti Guardrails Engine API Server on 0.0.0.0:8000...")
    uvicorn.run("guardrails_engine.api:app", host="0.0.0.0", port=8000, reload=False)


if __name__ == "__main__":
    main()
