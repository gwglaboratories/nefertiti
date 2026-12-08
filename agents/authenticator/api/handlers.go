package api

import (
	"context"
	"encoding/json"
	"log"
	"net/http"

	"agents/authenticator/services"
	"github.com/a2aproject/a2a-go/v2/a2a"
)

// AuthenticatorHandler handles identity-related requests.
type AuthenticatorHandler struct {
	auth *services.AuthService
}

// NewAuthenticatorHandler creates a new handler instance.
func NewAuthenticatorHandler(auth *services.AuthService) *AuthenticatorHandler {
	return &AuthenticatorHandler{auth: auth}
}

// TokenHandler handles JWT issuance.
func (h *AuthenticatorHandler) TokenHandler(w http.ResponseWriter, r *http.Request) {
	user := r.URL.Query().Get("user")
	tokenString, err := h.auth.SignToken(user)
	if err != nil {
		log.Printf("Sign error: %v", err)
		http.Error(w, "Failed to sign token", http.StatusInternalServerError)
		return
	}

	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(map[string]string{
		"access_token": tokenString,
		"token_type":   "Bearer",
		"expires_in":   "86400",
	})
}

// JwksHandler handles public key discovery.
func (h *AuthenticatorHandler) JwksHandler(w http.ResponseWriter, r *http.Request) {
	jwks, err := h.auth.GetJWKS()
	if err != nil {
		http.Error(w, "Failed to generate JWKS", http.StatusInternalServerError)
		return
	}

	w.Header().Set("Content-Type", "application/json")
	json.NewEncoder(w).Encode(jwks)
}

// AuthenticatorCardProducer produces agent cards.
type AuthenticatorCardProducer struct{}

func (p *AuthenticatorCardProducer) ExtendedCard(ctx context.Context, req *a2a.GetExtendedAgentCardRequest) (*a2a.AgentCard, error) {
	return &a2a.AgentCard{
		Name:        "Nefertiti Authenticator",
		Description: "Central Identity Provider for the Nefertiti A2A network.",
		Capabilities: a2a.AgentCapabilities{
			Streaming:         true,
			ExtendedAgentCard: true,
		},
		Skills: []a2a.AgentSkill{
			{
				ID:          "authentication",
				Name:        "JWT Issuance",
				Description: "Issues RSA-signed tokens for user identity propagation.",
				Tags:        []string{"security", "jwt", "auth", "rsa"},
			},
			{
				ID:          "jwks",
				Name:        "Key Discovery",
				Description: "Provides public keys via JWKS endpoint for automated trust verification.",
				Tags:        []string{"jwks", "discovery"},
			},
		},
	}, nil
}
