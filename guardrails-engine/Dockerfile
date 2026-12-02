FROM python:3.12-slim

WORKDIR /app

COPY pyproject.toml ./
COPY src ./src
COPY config ./config
COPY main.py ./

RUN pip install --no-cache-dir "nemoguardrails>=0.24.0" "fastapi>=0.110.0" "uvicorn>=0.28.0"

ENV PYTHONPATH=/app/src

EXPOSE 8000
CMD ["python", "main.py"]
