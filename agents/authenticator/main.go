package main

import (
	"crypto/tls"
	"crypto/x509"
	"fmt"
	"log"
	"net/http"
	"os"
	"strings"

	"agents/authenticator/api"
	"agents/authenticator/services"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
	"github.com/grandcat/zeroconf"
)

func main() {
	fmt.Println("Starting Nefertiti Authenticator Agent...")
	cfg := loadConfig()

	// Initialize Service Layer
	authService, err := services.NewAuthService()
	if err != nil {
		log.Fatalf("Failed to initialize AuthService: %v", err)
	}
	authenticatorCore := services.NewAuthenticatorCore()

	// Initialize API Layer
	handler := api.NewAuthenticatorHandler(authService)
	
	a2aHandler := a2asrv.NewHandler(authenticatorCore,
		a2asrv.WithExtendedAgentCardProducer(&api.AuthenticatorCardProducer{}),
	)
	restHandler := a2asrv.NewRESTHandler(a2aHandler)

	// Router setup
	http.Handle("/token", http.HandlerFunc(handler.TokenHandler))
	http.Handle("/jwks", http.HandlerFunc(handler.JwksHandler))
	http.Handle("/", restHandler)

	// mDNS Registration
	mdnsInstance := "Nefertiti Authenticator"
	mdnsPort := 8183
	if portStr := strings.TrimPrefix(cfg.Server.Addr, "localhost:"); portStr != cfg.Server.Addr {
		fmt.Sscanf(portStr, "%d", &mdnsPort)
	} else if portStr := strings.TrimPrefix(cfg.Server.Addr, ":"); portStr != cfg.Server.Addr {
		fmt.Sscanf(portStr, "%d", &mdnsPort)
	}

	mdnsServer, err := zeroconf.Register(mdnsInstance, "_a2a._tcp", "local.", mdnsPort, []string{"version=2.0", "type=auth"}, nil)
	if err != nil {
		log.Printf("Failed to register mDNS: %v", err)
	} else {
		defer mdnsServer.Shutdown()
		log.Printf("mDNS registered: %s on port %d", mdnsInstance, mdnsPort)
	}

	// TLS Setup
	caCert, err := os.ReadFile(cfg.Server.CAFile)
	if err != nil {
		log.Fatalf("Fatal: Failed to read CA cert: %v", err)
	}
	caCertPool := x509.NewCertPool()
	caCertPool.AppendCertsFromPEM(caCert)

	tlsConfig := &tls.Config{
		ClientAuth: tls.RequireAndVerifyClientCert,
		ClientCAs:  caCertPool,
	}

	server := &http.Server{
		Addr:      cfg.Server.Addr,
		TLSConfig: tlsConfig,
	}

	log.Printf("Authenticator listening on https://%s", cfg.Server.Addr)
	if err := server.ListenAndServeTLS(cfg.Server.CertFile, cfg.Server.KeyFile); err != nil {
		log.Fatalf("Server failed: %v", err)
	}
}
