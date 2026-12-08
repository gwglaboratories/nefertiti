//go:build devclient

package main

import (
	"context"
	"crypto/tls"
	"crypto/x509"
	"encoding/json"
	"flag"
	"fmt"
	"log"
	"net/http"
	"os"
	"time"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2aclient"
)

// discoverAuthenticator finds the authenticator via mDNS
func discoverAuthenticator(ctx context.Context) string {
	return ""
}

func fetchToken(authURL string, httpClient *http.Client) (string, error) {
	resp, err := httpClient.Get(authURL + "/token?user=nefertiti-cli-user")
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()

	var res struct {
		AccessToken string `json:"access_token"`
	}
	if err := json.NewDecoder(resp.Body).Decode(&res); err != nil {
		return "", err
	}
	return res.AccessToken, nil
}

func main() {
	url := flag.String("url", "https://localhost:8181", "Coordinator URL")
	msgText := flag.String("msg", "Research AI ethics", "Message to send")
	certFile := flag.String("cert", "certs/test.crt", "Client certificate file")
	keyFile := flag.String("key", "certs/test.key", "Client key file")
	caFile := flag.String("ca", "certs/ca.crt", "CA certificate file")
	flag.Parse()

	// 1. TLS and HTTP Client setup
	cert, err := tls.LoadX509KeyPair(*certFile, *keyFile)
	if err != nil {
		log.Fatalf("Fatal: Failed to load client cert/key pair (%s, %s): %v", *certFile, *keyFile, err)
	}
	caCert, err := os.ReadFile(*caFile)
	if err != nil {
		log.Fatalf("Fatal: Failed to read CA cert (%s): %v", *caFile, err)
	}
	caCertPool := x509.NewCertPool()
	caCertPool.AppendCertsFromPEM(caCert)

	tlsConfig := &tls.Config{
		Certificates: []tls.Certificate{cert},
		RootCAs:      caCertPool,
		MinVersion:   tls.VersionTLS12,
	}
	httpClient := &http.Client{
		Transport: &http.Transport{TLSClientConfig: tlsConfig},
		Timeout:   10 * time.Second,
	}

	// 2. Discover Authenticator and Get JWT
	fmt.Println("Nefertiti Client: Discovering Authenticator...")
	authURL := discoverAuthenticator(context.Background())
	if authURL == "" {
		log.Println("Warning: Authenticator not found via mDNS. Falling back to https://localhost:8183...")
		authURL = "https://localhost:8183"
	}

	token := ""
	if authURL != "" {
		fmt.Printf("Nefertiti Client: Attempting to fetch JWT from %s...\n", authURL)
		var err error
		token, err = fetchToken(authURL, httpClient)
		if err != nil {
			log.Printf("Error: Failed to fetch JWT from %s: %v", authURL, err)
		} else {
			fmt.Println("Nefertiti Client: JWT acquired successfully.")
		}
	}

	httpClient.Timeout = 0 // Reset for streaming

	// 3. Create A2A Client
	fmt.Printf("Nefertiti Client: Connecting to %s...\n", *url)
	endpoint := &a2a.AgentInterface{
		URL:             *url,
		ProtocolBinding: a2a.TransportProtocolHTTPJSON,
		ProtocolVersion: a2a.Version,
	}

	client, err := a2aclient.NewFromEndpoints(context.Background(), []*a2a.AgentInterface{endpoint}, a2aclient.WithRESTTransport(httpClient))
	if err != nil {
		log.Fatalf("Failed to create a2aclient: %v", err)
	}
	defer client.Destroy()

	// 4. Send message and read stream
	parts := []*a2a.Part{a2a.NewTextPart(*msgText)}
	if token != "" {
		parts = append(parts, a2a.NewTextPart("Bearer "+token))
	}

	req := &a2a.SendMessageRequest{
		Message: &a2a.Message{
			ID:    a2a.NewMessageID(),
			Role:  a2a.MessageRoleUser,
			Parts: parts,
		},
	}

	fmt.Printf(">>> Sending: %s\n", *msgText)
	ctx, cancel := context.WithTimeout(context.Background(), 5*time.Minute)
	defer cancel()

	for event, err := range client.SendStreamingMessage(ctx, req) {
		if err != nil {
			log.Fatalf("Stream error: %v", err)
		}

		switch v := event.(type) {
		case *a2a.Task:
			fmt.Printf("[EVENT] Task Created: %s\n", v.ID)
		case *a2a.TaskStatusUpdateEvent:
			state := string(v.Status.State)
			fmt.Printf("[EVENT] Status Update: %s\n", state)
			if v.Status.Message != nil {
				for _, p := range v.Status.Message.Parts {
					fmt.Printf("      > %v\n", p.Content)
				}
			}
		case *a2a.TaskArtifactUpdateEvent:
			if v.Artifact != nil {
				for _, p := range v.Artifact.Parts {
					fmt.Printf("[ARTIFACT] %v\n", p.Content)
				}
			}
		case *a2a.Message:
			fmt.Printf("[MESSAGE] From Agent: ")
			for _, p := range v.Parts {
				fmt.Printf("%v ", p.Content)
			}
			fmt.Println()
		default:
			fmt.Printf("[EVENT] %T\n", v)
		}
	}

	fmt.Println(">>> Stream closed.")
}
