package main

import (
	"crypto/rand"
	"crypto/rsa"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/pem"
	"math/big"
	"net"
	"os"
	"path/filepath"
	"time"
)

func main() {
	certDir := "certs"
	os.MkdirAll(certDir, 0755)

	// 1. Generate CA
	caPriv, _ := rsa.GenerateKey(rand.Reader, 4096)
	caTemplate := &x509.Certificate{
		SerialNumber: big.NewInt(1),
		Subject: pkix.Name{
			Organization: []string{"Nefertiti CA"},
		},
		SubjectKeyId:          []byte{1, 2, 3, 4, 5},
		NotBefore:             time.Now(),
		NotAfter:              time.Now().AddDate(10, 0, 0),
		IsCA:                  true,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth, x509.ExtKeyUsageServerAuth},
		KeyUsage:              x509.KeyUsageDigitalSignature | x509.KeyUsageCertSign,
		BasicConstraintsValid: true,
	}
	caBytes, _ := x509.CreateCertificate(rand.Reader, caTemplate, caTemplate, &caPriv.PublicKey, caPriv)
	savePEM(filepath.Join(certDir, "ca.crt"), "CERTIFICATE", caBytes)
	savePEM(filepath.Join(certDir, "ca.key"), "RSA PRIVATE KEY", x509.MarshalPKCS1PrivateKey(caPriv))

	// 2. Generate Coordinator Cert
	genCert(certDir, "coordinator", caTemplate, caPriv)

	// 3. Generate Research Agent Cert
	genCert(certDir, "research", caTemplate, caPriv)

	// 4. Generate Test Cert
	genCert(certDir, "test", caTemplate, caPriv)

	// 5. Generate Security Agent Cert
	genCert(certDir, "security", caTemplate, caPriv)

	// 6. Generate Infrastructure Agent Cert
	genCert(certDir, "infrastructure", caTemplate, caPriv)
}

func genCert(dir, name string, caTemplate *x509.Certificate, caPriv *rsa.PrivateKey) {
	priv, _ := rsa.GenerateKey(rand.Reader, 2048)
	template := &x509.Certificate{
		SerialNumber: big.NewInt(2),
		Subject: pkix.Name{
			Organization: []string{"Nefertiti"},
			CommonName:   name,
		},
		NotBefore:    time.Now(),
		NotAfter:     time.Now().AddDate(1, 0, 0),
		SubjectKeyId: []byte{1, 2, 3, 4, 6},
		ExtKeyUsage:  []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth, x509.ExtKeyUsageServerAuth},
		KeyUsage:     x509.KeyUsageDigitalSignature,
		DNSNames:     []string{"localhost"},
		IPAddresses:  []net.IP{net.ParseIP("127.0.0.1")},
	}
	derBytes, _ := x509.CreateCertificate(rand.Reader, template, caTemplate, &priv.PublicKey, caPriv)
	savePEM(filepath.Join(dir, name+".crt"), "CERTIFICATE", derBytes)
	savePEM(filepath.Join(dir, name+".key"), "RSA PRIVATE KEY", x509.MarshalPKCS1PrivateKey(priv))
}

func savePEM(filename, pemType string, bytes []byte) {
	file, _ := os.Create(filename)
	defer file.Close()
	pem.Encode(file, &pem.Block{Type: pemType, Bytes: bytes})
}
