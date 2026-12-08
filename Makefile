# Nefertiti Linux Makefile
# Usage: make [target]

BINARY_DIR    := deployments/bin
FRONTEND_DIST := deployments/frontend
AGENT_DIR     := agents
FRONTEND_SRC  := frontend
PROD_DIR      := release
BACKEND_DIR   := backend
PACKAGES_DIR  := release/packages

.PHONY: all deploy clean test release package \
        deploy-frontend deploy-backend deploy-hive-monitor deploy-coordinator deploy-research-api deploy-research \
        agents copy-assets \
        build-coordinator build-security build-research build-research-api build-infrastructure build-auth build-client build-server build-frontend build-self-improving build-coder-crew build-hive-monitor \
        release-coordinator release-infrastructure release-research release-security release-server release-self-improving release-coder-crew \
        package-coordinator package-infrastructure package-research package-security package-server package-self-improving package-coder-crew

agents: build-coordinator build-auth build-security build-infrastructure build-research build-client build-coder-crew build-hive-monitor copy-assets

SUDO          ?= $(if $(wildcard $(CURDIR)/tmp/sudo),$(CURDIR)/tmp/sudo,sudo)
UV            ?= $(shell command -v uv 2>/dev/null || echo $(HOME)/.local/bin/uv)
DEPLOY_USER   ?= $(shell id -un)
DEPLOY_GROUP  ?= $(shell id -gn)

# ─── All (full production pipeline) ─────────────────────────────────────────
all: deploy release package

# ─── Deploy (native Linux binaries) ──────────────────────────────────────────
deploy: build-coordinator build-security build-research build-research-api build-infrastructure build-auth build-client build-server build-frontend build-self-improving build-coder-crew build-hive-monitor copy-assets
	@echo "=== Starting deployment to /opt/nefertiti ==="
	$(SUDO) mkdir -p /opt/nefertiti /opt/nefertiti/certs /opt/nefertiti/data /opt/nefertiti/frontend /opt/nefertiti/audio/stt /opt/nefertiti/audio/voice /opt/nefertiti/hermes /opt/nefertiti/fastfit-classifier /opt/nefertiti/laya-engine /opt/nefertiti/guardrails-engine
	
	@echo "Stopping running services before updating binaries..."
	-$(SUDO) systemctl stop nefertiti-*.service
	
	@echo "Copying binaries directly to /opt/nefertiti..."
	$(SUDO) cp $(BINARY_DIR)/coordinator /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/authenticator /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/security /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/research /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/infrastructure /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/coder /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/hivemonitor /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/client /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/server /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/research-api /opt/nefertiti/
	$(SUDO) cp $(BINARY_DIR)/self-improving /opt/nefertiti/
	
	@echo "Copying configuration and assets..."
	$(SUDO) cp -r $(BINARY_DIR)/certs/* /opt/nefertiti/certs/
	[ -f $(BINARY_DIR)/config.yaml ] && $(SUDO) cp $(BINARY_DIR)/config.yaml /opt/nefertiti/config.yaml || true
	$(SUDO) cp .env /opt/nefertiti/.env
	$(SUDO) sed -i 's|RESEARCH_API_URL=.*|RESEARCH_API_URL=http://localhost:8180|g' /opt/nefertiti/.env
	
	@echo "Copying Python service files..."
	$(SUDO) cp -r fastfit-classifier/* /opt/nefertiti/fastfit-classifier/
	$(SUDO) rm -rf /opt/nefertiti/laya-engine/.venv
	$(SUDO) rsync -av --exclude='.venv' laya-engine/ /opt/nefertiti/laya-engine/
	$(SUDO) cp -r audio/stt/* /opt/nefertiti/audio/stt/
	$(SUDO) cp -r audio/voice/* /opt/nefertiti/audio/voice/
	$(SUDO) rm -rf /opt/nefertiti/guardrails-engine/.venv
	$(SUDO) rsync -av --exclude='.venv' guardrails-engine/ /opt/nefertiti/guardrails-engine/
	
	@echo "Syncing Python service dependencies using uv..."
	cd /opt/nefertiti/fastfit-classifier && $(SUDO) $(UV) sync --python 3.11 --frozen --no-install-project --no-dev
	cd /opt/nefertiti/laya-engine && $(SUDO) $(UV) venv .venv && $(SUDO) $(UV) pip install laya fastapi uvicorn
	cd /opt/nefertiti/audio/stt && $(SUDO) $(UV) sync --python 3.11 --frozen --no-install-project --no-dev
	cd /opt/nefertiti/audio/voice && $(SUDO) $(UV) sync --python 3.11 --frozen --no-install-project --no-dev
	cd /opt/nefertiti/guardrails-engine && $(SUDO) $(UV) sync --python 3.11 --frozen --no-install-project --no-dev
	
	@echo "Copying Hermes configs..."
	$(SUDO) cp container/config.yaml /opt/nefertiti/hermes/config.yaml
	$(SUDO) cp container/.env /opt/nefertiti/hermes/.env
	@if grep -qE '^FIRECRAWL_API_KEY=.+' .env; then \
		FC_KEY="$$(grep -E '^FIRECRAWL_API_KEY=' .env | head -n1 | cut -d= -f2-)"; \
		$(SUDO) sed -i '/^#* *FIRECRAWL_API_KEY=/d' /opt/nefertiti/hermes/.env; \
		printf '\nFIRECRAWL_API_KEY=%s\n' "$$FC_KEY" | $(SUDO) tee -a /opt/nefertiti/hermes/.env >/dev/null; \
	fi
	
	@echo "Copying frontend files..."
	$(SUDO) cp -r frontend/* /opt/nefertiti/frontend/
	
	@echo "Installing systemd service files..."
	$(SUDO) cp deployments/services/nefertiti-*.service /opt/nefertiti/
	$(SUDO) cp deployments/services/nefertiti-*.service /etc/systemd/system/
	$(SUDO) chown -R $(DEPLOY_USER):$(DEPLOY_GROUP) /opt/nefertiti
	$(SUDO) systemctl daemon-reload
	
	@echo "Enabling and starting all Nefertiti services..."
	$(SUDO) systemctl enable nefertiti-authenticator.service nefertiti-coordinator.service nefertiti-subagent-research.service nefertiti-subagent-infrastructure.service nefertiti-subagent-security.service nefertiti-subagent-coder.service nefertiti-subagent-hivemonitor.service nefertiti-laya.service nefertiti-guardrails.service nefertiti-research-api.service nefertiti-self-improving.service nefertiti-audio-stt.service nefertiti-audio-tts.service nefertiti-hermes-agent.service nefertiti-backend.service nefertiti-frontend.service nefertiti-ngrok.service
	$(SUDO) systemctl restart nefertiti-authenticator.service nefertiti-coordinator.service nefertiti-subagent-research.service nefertiti-subagent-infrastructure.service nefertiti-subagent-security.service nefertiti-subagent-coder.service nefertiti-subagent-hivemonitor.service nefertiti-laya.service nefertiti-guardrails.service nefertiti-research-api.service nefertiti-self-improving.service nefertiti-audio-stt.service nefertiti-audio-tts.service nefertiti-hermes-agent.service nefertiti-backend.service nefertiti-frontend.service nefertiti-ngrok.service

	
	@echo "=== Deployment to /opt/nefertiti complete ==="


test:
	go test -C $(AGENT_DIR) -v ./test/...

$(BINARY_DIR):
	mkdir -p $(BINARY_DIR)

$(FRONTEND_DIST):
	mkdir -p $(FRONTEND_DIST)

copy-assets: $(BINARY_DIR)
	mkdir -p $(BINARY_DIR)/certs
	cp -r $(AGENT_DIR)/certs/* $(BINARY_DIR)/certs/
	[ -f $(AGENT_DIR)/config.yaml ] && cp $(AGENT_DIR)/config.yaml $(BINARY_DIR)/config.yaml || true

# ─── Linux builds ─────────────────────────────────────────────────────────────
build-coordinator: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -o ../$(BINARY_DIR)/coordinator ./coordinator

build-security: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -o ../$(BINARY_DIR)/security ./subagents/security

build-research: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -o ../$(BINARY_DIR)/research ./subagents/research

build-research-api: $(BINARY_DIR)
	cd research-api && cargo build --release
	cp research-api/target/release/hive-research-service $(BINARY_DIR)/research-api

build-self-improving: $(BINARY_DIR)
	cd self-improving && cargo build --release
	cp self-improving/target/release/self-improving-rust $(BINARY_DIR)/self-improving

build-infrastructure: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -o ../$(BINARY_DIR)/infrastructure ./subagents/infrastructure

build-auth: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -o ../$(BINARY_DIR)/authenticator ./authenticator

build-client: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -tags devclient -o ../$(BINARY_DIR)/client ./cmd/client

build-coder-crew: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -o ../$(BINARY_DIR)/coder ./subagents/coder-crew

build-hive-monitor: $(BINARY_DIR)
	go build -C $(AGENT_DIR) -o ../$(BINARY_DIR)/hivemonitor ./subagents/hivemonitor

build-server: $(BINARY_DIR)
	cd $(BACKEND_DIR) && cargo build --release
	cp $(BACKEND_DIR)/target/release/server $(BINARY_DIR)/server

build-frontend: $(FRONTEND_DIST)
	cd $(FRONTEND_SRC) && npm install && npm run build
	rm -rf $(FRONTEND_DIST)/*
	cp -r $(FRONTEND_SRC)/dist/* $(FRONTEND_DIST)/

# ─── Quick deploys (single service; no full redeploy) ────────────────────────
# make deploy-frontend : build the React app and publish dist/ + .env to /opt/nefertiti/frontend,
#                        then restart nefertiti-frontend (vite preview serves /opt/nefertiti/frontend/dist)
deploy-frontend:
	cd $(FRONTEND_SRC) && npm install && npm run build
	$(SUDO) mkdir -p /opt/nefertiti/frontend
	$(SUDO) rm -rf /opt/nefertiti/frontend/dist
	$(SUDO) cp -r $(FRONTEND_SRC)/dist /opt/nefertiti/frontend/dist
	$(SUDO) cp $(FRONTEND_SRC)/.env /opt/nefertiti/frontend/.env
	$(SUDO) systemctl restart nefertiti-frontend.service
	@sleep 3; systemctl is-active nefertiti-frontend.service

# make deploy-backend : build the Rust server, swap the binary in /opt/nefertiti and restart nefertiti-backend
deploy-backend: build-server
	$(SUDO) systemctl stop nefertiti-backend.service
	$(SUDO) cp $(BINARY_DIR)/server /opt/nefertiti/server.new
	$(SUDO) mv -f /opt/nefertiti/server.new /opt/nefertiti/server
	$(SUDO) systemctl start nefertiti-backend.service
	@sleep 3; systemctl is-active nefertiti-backend.service

# make deploy-laya : sync Laya Decision Engine code to /opt/nefertiti/laya-engine and restart nefertiti-laya
deploy-laya:
	$(SUDO) cp laya-engine/laya_engine.py /opt/nefertiti/laya-engine/laya_engine.py
	$(SUDO) cp laya-engine/service.py /opt/nefertiti/laya-engine/service.py
	$(SUDO) chown $(DEPLOY_USER):$(DEPLOY_GROUP) /opt/nefertiti/laya-engine/laya_engine.py /opt/nefertiti/laya-engine/service.py
	$(SUDO) systemctl restart nefertiti-laya.service
	@sleep 4; systemctl is-active nefertiti-laya.service

# make deploy-hive-monitor : build Hive Monitor, install systemd service and restart
deploy-hive-monitor: build-hive-monitor copy-assets
	$(SUDO) systemctl stop nefertiti-subagent-hivemonitor.service 2>/dev/null || true
	$(SUDO) cp $(BINARY_DIR)/hivemonitor /opt/nefertiti/hivemonitor.new
	$(SUDO) mv -f /opt/nefertiti/hivemonitor.new /opt/nefertiti/hivemonitor
	$(SUDO) cp deployments/services/nefertiti-subagent-hivemonitor.service /etc/systemd/system/
	$(SUDO) cp deployments/services/nefertiti-subagent-hivemonitor.service /opt/nefertiti/
	$(SUDO) cp $(AGENT_DIR)/config.yaml /opt/nefertiti/config.yaml
	$(SUDO) systemctl daemon-reload
	$(SUDO) systemctl enable nefertiti-subagent-hivemonitor.service
	$(SUDO) systemctl restart nefertiti-subagent-hivemonitor.service
	@sleep 2; systemctl is-active nefertiti-subagent-hivemonitor.service

# make deploy-security : build Security Agent, update binary and restart
deploy-security: build-security copy-assets
	$(SUDO) systemctl stop nefertiti-subagent-security.service 2>/dev/null || true
	$(SUDO) cp $(BINARY_DIR)/security /opt/nefertiti/security.new
	$(SUDO) mv -f /opt/nefertiti/security.new /opt/nefertiti/security
	$(SUDO) cp $(AGENT_DIR)/config.yaml /opt/nefertiti/config.yaml
	$(SUDO) systemctl daemon-reload
	$(SUDO) systemctl restart nefertiti-subagent-security.service
	@sleep 2; systemctl is-active nefertiti-subagent-security.service

# make deploy-coordinator : build Coordinator, update binary and restart
deploy-coordinator: build-coordinator copy-assets
	$(SUDO) systemctl stop nefertiti-coordinator.service 2>/dev/null || true
	$(SUDO) cp $(BINARY_DIR)/coordinator /opt/nefertiti/coordinator.new
	$(SUDO) mv -f /opt/nefertiti/coordinator.new /opt/nefertiti/coordinator
	$(SUDO) cp $(AGENT_DIR)/config.yaml /opt/nefertiti/config.yaml
	$(SUDO) systemctl daemon-reload
	$(SUDO) systemctl restart nefertiti-coordinator.service
	@sleep 2; systemctl is-active nefertiti-coordinator.service

# make deploy-research-api : build Rust Research API, update binary in /opt/nefertiti and restart
deploy-research-api: build-research-api
	$(SUDO) systemctl stop nefertiti-research-api.service 2>/dev/null || true
	$(SUDO) cp $(BINARY_DIR)/research-api /opt/nefertiti/research-api.new
	$(SUDO) mv -f /opt/nefertiti/research-api.new /opt/nefertiti/research-api
	$(SUDO) systemctl restart nefertiti-research-api.service
	@sleep 2; systemctl is-active nefertiti-research-api.service

# make deploy-research : build Mustafa Research Agent, update binary and restart
deploy-research: build-research copy-assets
	$(SUDO) systemctl stop nefertiti-subagent-research.service 2>/dev/null || true
	$(SUDO) cp $(BINARY_DIR)/research /opt/nefertiti/research.new
	$(SUDO) mv -f /opt/nefertiti/research.new /opt/nefertiti/research
	$(SUDO) systemctl restart nefertiti-subagent-research.service
	@sleep 2; systemctl is-active nefertiti-subagent-research.service

# make deploy-coder-crew : build Coder Crew Development Agent, update binary and restart
deploy-coder-crew: build-coder-crew copy-assets
	$(SUDO) systemctl stop nefertiti-subagent-coder.service 2>/dev/null || true
	$(SUDO) cp $(BINARY_DIR)/coder /opt/nefertiti/coder.new
	$(SUDO) mv -f /opt/nefertiti/coder.new /opt/nefertiti/coder
	$(SUDO) cp $(AGENT_DIR)/config.yaml /opt/nefertiti/config.yaml
	$(SUDO) cp deployments/services/nefertiti-subagent-coder.service /etc/systemd/system/
	$(SUDO) cp deployments/services/nefertiti-subagent-coder.service /opt/nefertiti/
	$(SUDO) systemctl daemon-reload
	$(SUDO) systemctl restart nefertiti-subagent-coder.service
	@sleep 2; systemctl is-active nefertiti-subagent-coder.service

# ─── Release (stage binaries into installer folders) ─────────────────────────
release: release-coordinator release-infrastructure release-research release-security release-server release-self-improving release-coder-crew release-hive-monitor

release-coordinator:
	cp $(BINARY_DIR)/coordinator $(PROD_DIR)/coordinator/opt/gwglaboratories/nefertiti-coordinator

release-infrastructure:
	cp $(BINARY_DIR)/infrastructure $(PROD_DIR)/infrastructure/opt/gwglaboratories/nefertiti-infrastructure

release-research:
	cp $(BINARY_DIR)/research-api $(PROD_DIR)/research/opt/gwglaboratories/nefertiti-research

release-security:
	cp $(BINARY_DIR)/security $(PROD_DIR)/security/opt/gwglaboratories/nefertiti-security

release-server:
	cp $(BINARY_DIR)/server $(PROD_DIR)/server/opt/gwglaboratories/nefertiti-server
	rm -rf $(PROD_DIR)/server/opt/gwglaboratories/web
	mkdir -p $(PROD_DIR)/server/opt/gwglaboratories/web
	cp -r $(FRONTEND_DIST)/* $(PROD_DIR)/server/opt/gwglaboratories/web/

release-self-improving:
	mkdir -p $(PROD_DIR)/self-improving/opt/gwglaboratories
	cp $(BINARY_DIR)/self-improving $(PROD_DIR)/self-improving/opt/gwglaboratories/nefertiti-self-improving

release-coder-crew:
	mkdir -p $(PROD_DIR)/coder-crew/opt/gwglaboratories
	cp $(BINARY_DIR)/coder $(PROD_DIR)/coder-crew/opt/gwglaboratories/nefertiti-coder

release-hive-monitor:
	mkdir -p $(PROD_DIR)/hivemonitor/opt/gwglaboratories
	cp $(BINARY_DIR)/hivemonitor $(PROD_DIR)/hivemonitor/opt/gwglaboratories/nefertiti-hivemonitor

# ─── Package (.deb creation) ─────────────────────────────────────────────────
package: package-coordinator package-infrastructure package-research package-security package-server package-self-improving package-coder-crew

$(PACKAGES_DIR):
	mkdir -p $(PACKAGES_DIR)

package-coordinator: $(PACKAGES_DIR)
	chmod 755 $(PROD_DIR)/coordinator/DEBIAN/postinst
	dpkg-deb --build $(PROD_DIR)/coordinator $(PACKAGES_DIR)/nefertiti-coordinator.deb

package-infrastructure: $(PACKAGES_DIR)
	chmod 755 $(PROD_DIR)/infrastructure/DEBIAN/postinst
	dpkg-deb --build $(PROD_DIR)/infrastructure $(PACKAGES_DIR)/nefertiti-infrastructure.deb

package-research: $(PACKAGES_DIR)
	chmod 755 $(PROD_DIR)/research/DEBIAN/postinst
	dpkg-deb --build $(PROD_DIR)/research $(PACKAGES_DIR)/nefertiti-research.deb

package-security: $(PACKAGES_DIR)
	chmod 755 $(PROD_DIR)/security/DEBIAN/postinst
	dpkg-deb --build $(PROD_DIR)/security $(PACKAGES_DIR)/nefertiti-security.deb

package-server: $(PACKAGES_DIR)
	chmod 755 $(PROD_DIR)/server/DEBIAN/postinst
	dpkg-deb --build $(PROD_DIR)/server $(PACKAGES_DIR)/nefertiti-server.deb

package-self-improving: $(PACKAGES_DIR)
	chmod 755 $(PROD_DIR)/self-improving/DEBIAN/postinst
	dpkg-deb --build $(PROD_DIR)/self-improving $(PACKAGES_DIR)/nefertiti-self-improving.deb

package-coder-crew: $(PACKAGES_DIR)
	chmod 755 $(PROD_DIR)/coder-crew/DEBIAN/postinst
	dpkg-deb --build $(PROD_DIR)/coder-crew $(PACKAGES_DIR)/nefertiti-coder.deb

# ─── Clean ───────────────────────────────────────────────────────────────────
clean:
	rm -rf $(BINARY_DIR)
	rm -rf $(FRONTEND_DIST)
	rm -rf $(PACKAGES_DIR)
