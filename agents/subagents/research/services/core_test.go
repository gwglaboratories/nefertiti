package services

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
)

func TestExtractURLsAndExpectedRecords(t *testing.T) {
	urls := ExtractURLs("Summarize https://www.gov.uk/publications/report.pdf) and https://data.gov/suppliers.csv.")
	if len(urls) != 2 {
		t.Fatalf("expected 2 URLs, got %d: %v", len(urls), urls)
	}
	if urls[0] != "https://www.gov.uk/publications/report.pdf" || urls[1] != "https://data.gov/suppliers.csv" {
		t.Fatalf("unexpected cleaned URLs: %v", urls)
	}
	exp := ExtractExpectedRecordCount("procurement task returned zero supplier rows against 30 expected entries")
	if exp == nil || *exp != 30 {
		t.Fatalf("expected 30, got %v", exp)
	}
}

func TestEnrichPromptWithRetrievalLogsFourStagesAndPartialRecords(t *testing.T) {
	status200 := 200
	exp30 := 30
	ver10 := 10
	mis20 := 20
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Header.Get("X-Internal-Token") != "test-tok" {
			w.WriteHeader(http.StatusUnauthorized)
			return
		}
		if r.URL.Path == "/scrape" {
			resp := ScrapeAPIResponse{
				Success: true,
				Result: &ResearchAPIResult{
					Source:  "direct-http-csv",
					Title:   "Official CSV Dataset",
					Summary: "supplier_id,name\nSUP-001,Alpha",
					URL:     "https://procurement.gov/suppliers.csv",
				},
				Diagnostics: RetrievalDiagnostics{
					BrowsingAvailable:   true,
					BrowsingBackends:    []string{"firecrawl", "direct-http"},
					RequestAttempted:    true,
					SourceLoaded:        true,
					ExtractionSucceeded: true,
					SelectedFormat:      "csv",
					FailureStage:        "partial_records",
					FailureReason:       "Verified 10 of 30 expected records (20 missing)",
					ExpectedRecords:     &exp30,
					VerifiedRecordsCount: &ver10,
					MissingRecordsCount: &mis20,
					AlternateFormatsTried: []RetrievalAttemptLog{
						{
							Format:              "csv",
							URL:                 "https://procurement.gov/suppliers.csv",
							SourceLoaded:        true,
							ExtractionSucceeded: true,
							HTTPStatus:          &status200,
						},
					},
				},
			}
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(resp)
			return
		}
		w.WriteHeader(http.StatusNotFound)
	}))
	defer srv.Close()

	core := &ResearchCore{
		ResearchAPIURL: srv.URL,
		InternalToken:  "test-tok",
		HTTPClient:     srv.Client(),
	}

	enriched := core.enrichPromptWithRetrieval(context.Background(), "Extract 30 supplier rows from https://procurement.gov/suppliers", nil)
	for _, want := range []string{
		"[VERIFIED PARTIAL RESULTS]",
		"Browsing available: true",
		"Request attempted: true",
		"Source loaded: true",
		"Extraction succeeded: true",
		"Alternate official formats tried: csv",
		"10 verified of 30 expected (20 missing)",
		"SUP-001,Alpha",
	} {
		if !strings.Contains(enriched, want) {
			t.Fatalf("expected enriched prompt to contain %q, got:\n%s", want, enriched)
		}
	}
}
