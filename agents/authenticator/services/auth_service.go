package services

import (
	"crypto/rand"
	"crypto/rsa"
	"encoding/base64"
	"math/big"
	"time"

	"github.com/golang-jwt/jwt/v5"
)

// AuthService manages RSA keys and token issuance.
type AuthService struct {
	privateKey *rsa.PrivateKey
	kid        string
}

// NewAuthService initializes a new AuthService with a generated RSA key.
func NewAuthService() (*AuthService, error) {
	priv, err := rsa.GenerateKey(rand.Reader, 2048)
	if err != nil {
		return nil, err
	}
	return &AuthService{
		privateKey: priv,
		kid:        "nefertiti-key-1",
	}, nil
}

// SignToken generates a signed JWT for a user.
func (s *AuthService) SignToken(user string) (string, error) {
	if user == "" {
		user = "default-user"
	}

	token := jwt.NewWithClaims(jwt.SigningMethodRS256, jwt.MapClaims{
		"sub":  user,
		"iss":  "nefertiti-authenticator",
		"exp":  time.Now().Add(time.Hour * 24).Unix(),
		"iat":  time.Now().Unix(),
		"role": "agent-user",
	})
	token.Header["kid"] = s.kid

	return token.SignedString(s.privateKey)
}

// GetJWKS returns the public key in JWKS format.
func (s *AuthService) GetJWKS() (map[string]interface{}, error) {
	publicKey := s.privateKey.PublicKey
	n := base64.RawURLEncoding.EncodeToString(publicKey.N.Bytes())
	e := base64.RawURLEncoding.EncodeToString(big.NewInt(int64(publicKey.E)).Bytes())

	jwk := map[string]interface{}{
		"kty": "RSA",
		"use": "sig",
		"kid": s.kid,
		"alg": "RS256",
		"n":   n,
		"e":   e,
	}

	return map[string]interface{}{
		"keys": []interface{}{jwk},
	}, nil
}
