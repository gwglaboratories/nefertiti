FROM python:3.12-slim

WORKDIR /app

RUN pip install --no-cache-dir fastapi uvicorn pydantic

COPY laya_engine.py service.py ./

EXPOSE 8088
CMD ["python", "service.py"]
