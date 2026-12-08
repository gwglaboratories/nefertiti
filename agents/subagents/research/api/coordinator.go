package api

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"fmt"
	"net/http"
	"os"
	"strings"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2aclient"
)

// CoordinatorClient handles communication with the coordinator agent.
type CoordinatorClient struct {
	URL      string
	CertFile string
	KeyFile  string
	CAFile   string
}

// NewCoordinatorClient creates a new client for the coordinator.
func NewCoordinatorClient(url, certFile, keyFile, caFile string) *CoordinatorClient {
	if url == "" {
		url = "https://localhost:8181"
	}
	return &CoordinatorClient{
		URL:      url,
		CertFile: certFile,
		KeyFile:  keyFile,
		CAFile:   caFile,
	}
}

// VerifyFindings sends a verification message back to the coordinator.
func (c *CoordinatorClient) VerifyFindings(ctx context.Context, contextID string, message string, token string) error {
	endpoint := &a2a.AgentInterface{
		URL:             c.URL,
		ProtocolBinding: a2a.TransportProtocolHTTPJSON,
		ProtocolVersion: a2a.Version,
	}

	cert, err := tls.LoadX509KeyPair(c.CertFile, c.KeyFile)
	if err != nil {
		return fmt.Errorf("failed to load research cert: %w", err)
	}
	caCert, err := os.ReadFile(c.CAFile)
	if err != nil {
		return fmt.Errorf("failed to read CA cert: %w", err)
	}
	caPool := x509.NewCertPool()
	if !caPool.AppendCertsFromPEM(caCert) {
		return fmt.Errorf("failed to parse CA cert %s", c.CAFile)
	}

	tlsConfig := &tls.Config{
		MinVersion:   tls.VersionTLS12,
		Certificates: []tls.Certificate{cert},
		RootCAs:      caPool,
	}
	httpClient := &http.Client{
		Transport: &http.Transport{
			TLSClientConfig: tlsConfig,
		},
	}

	client, err := a2aclient.NewFromEndpoints(ctx, []*a2a.AgentInterface{endpoint}, a2aclient.WithRESTTransport(httpClient))
	if err != nil {
		return err
	}
	defer client.Destroy()

	parts := []*a2a.Part{a2a.NewTextPart(message)}
	if token != "" {
		// Ensure the token starts with "Bearer " if not already present
		if !strings.HasPrefix(token, "Bearer ") {
			token = "Bearer " + token
		}
		parts = append(parts, a2a.NewTextPart(token))
	}

	req := &a2a.SendMessageRequest{
		Message: &a2a.Message{
			ID:        a2a.NewMessageID(),
			Role:      a2a.MessageRoleAgent,
			ContextID: contextID,
			Parts:     parts,
		},
	}

	for _, err := range client.SendStreamingMessage(ctx, req) {
		if err != nil {
			return err
		}
	}

	return nil
}


