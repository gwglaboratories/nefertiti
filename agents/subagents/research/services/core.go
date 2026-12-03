package services

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"iter"
	"log"
	"net/http"
	"os"
	"regexp"
	"strconv"
	"strings"
	"time"

	"agents/subagents/research/api"
	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
)

const SystemPrompt = `You are Mustafa, a Research Agent. Analyze verified information carefully and return ONE concise, self-contained conclusion per task. Never append a duplicate or contradictory second summary. Ensure your summary strictly matches all computed figures: if two or more options tie on total cost, price, or score (e.g., £120 vs £120), explicitly report the tie and list all tied options rather than declaring a sole winner. When sources, PDFs, or records cannot be fully retrieved, explicitly report: (1) retrieval diagnostics (whether browsing was available, whether the request was attempted, whether the source loaded, whether extraction succeeded, and any alternate official formats tried), (2) all verified partial results, and (3) exact missing records or expected-vs-verified gaps (e.g., X of 30 expected entries). Never fabricate placeholder entities, suppliers, or figures, and supply a template ONLY when the user explicitly requests one.`

var (
	urlExtractRe        = regexp.MustCompile(`https?://[^\s<>\]\)"']+`)
	expectedRecordsRes  = []*regexp.Regexp{
		regexp.MustCompile(`(?i)\b(\d{1,5})\s+(?:expected\s+)?(?:supplier|vendor|procurement|contract|award)\s*(?:rows?|entries|records?|items?|suppliers?|vendors?)?\b`),
		regexp.MustCompile(`(?i)\b(?:top|all|first|at\s+least|expected|against)\s+(\d{1,5})\s+(?:expected\s+)?(?:supplier|vendor|procurement|rows?|entries|records?|items?|suppliers?|vendors?)\b`),
		regexp.MustCompile(`(?i)\b(\d{1,5})\s+expected\s+(?:rows?|entries|records?|suppliers?|vendors?)\b`),
	}
)

// RetrievalAttemptLog mirrors research-api's per-attempt diagnostic log.
type RetrievalAttemptLog struct {
	Format              string `json:"format"`
	URL                 string `json:"url"`
	Provider            string `json:"provider"`
	IsAlternateFormat   bool   `json:"is_alternate_format"`
	RequestAttempted    bool   `json:"request_attempted"`
	SourceLoaded        bool   `json:"source_loaded"`
	ExtractionSucceeded bool   `json:"extraction_succeeded"`
	HTTPStatus          *int   `json:"http_status"`
	ContentType         string `json:"content_type"`
	BytesLoaded         int    `json:"bytes_loaded"`
	ExtractedChars      int    `json:"extracted_chars"`
	ExtractedRecords    *int   `json:"extracted_records"`
	Error               string `json:"error"`
}

// RetrievalDiagnostics mirrors research-api's 4-stage retrieval diagnostics.
type RetrievalDiagnostics struct {
	BrowsingAvailable       bool                  `json:"browsing_available"`
	BrowsingBackends        []string              `json:"browsing_backends"`
	RequestAttempted        bool                  `json:"request_attempted"`
	SourceLoaded            bool                  `json:"source_loaded"`
	ExtractionSucceeded     bool                  `json:"extraction_succeeded"`
	FailureStage            string                `json:"failure_stage"`
	FailureReason           string                `json:"failure_reason"`
	SelectedFormat          string                `json:"selected_format"`
	SelectedURL             string                `json:"selected_url"`
	AlternateFormatsTried   []RetrievalAttemptLog `json:"alternate_formats_tried"`
	ExpectedRecords         *int                  `json:"expected_records"`
	VerifiedRecordsCount    *int                  `json:"verified_records_count"`
	MissingRecordsCount     *int                  `json:"missing_records_count"`
	PartialResultsAvailable bool                  `json:"partial_results_available"`
}

type ResearchAPIResult struct {
	Source         string  `json:"source"`
	Title          string  `json:"title"`
	Summary        string  `json:"summary"`
	URL            string  `json:"url"`
	RelevanceScore float32 `json:"relevance_score"`
}

type ScrapeAPIResponse struct {
	Success       bool                 `json:"success"`
	Result        *ResearchAPIResult   `json:"result"`
	PartialResult *ResearchAPIResult   `json:"partial_result"`
	Error         string               `json:"error"`
	Diagnostics   RetrievalDiagnostics `json:"diagnostics"`
}

type SearchAPIResponse struct {
	Query        string               `json:"query"`
	Results      []ResearchAPIResult  `json:"results"`
	TotalResults int                  `json:"total_results"`
	Diagnostics  RetrievalDiagnostics `json:"diagnostics"`
}

// ExtractURLs returns deduplicated HTTP(S) URLs found in text.
func ExtractURLs(text string) []string {
	matches := urlExtractRe.FindAllString(text, -1)
	seen := make(map[string]struct{}, len(matches))
	out := make([]string, 0, len(matches))
	for _, m := range matches {
		cleaned := strings.TrimRight(m, `.,;:)]>"'`)
		if cleaned == "" {
			continue
		}
		if _, ok := seen[cleaned]; !ok {
			seen[cleaned] = struct{}{}
			out = append(out, cleaned)
		}
	}
	return out
}

// ExtractExpectedRecordCount parses expected record counts like "30 expected entries" or "30 supplier rows".
func ExtractExpectedRecordCount(text string) *int {
	for _, re := range expectedRecordsRes {
		if m := re.FindStringSubmatch(text); len(m) >= 2 {
			if n, err := strconv.Atoi(m[1]); err == nil && n > 0 {
				return &n
			}
		}
	}
	return nil
}

// FormatRetrievalDiagnostics builds a deterministic diagnostic summary block for LLM grounding.
func FormatRetrievalDiagnostics(target string, diag RetrievalDiagnostics, fallbackExpected *int) string {
	backends := "none"
	if len(diag.BrowsingBackends) > 0 {
		backends = strings.Join(diag.BrowsingBackends, ", ")
	}
	selectedFmt := diag.SelectedFormat
	if selectedFmt == "" {
		selectedFmt = "none"
	}
	lines := []string{
		fmt.Sprintf("- Target: %s", target),
		fmt.Sprintf("- Browsing available: %t (backends: %s)", diag.BrowsingAvailable, backends),
		fmt.Sprintf("- Request attempted: %t", diag.RequestAttempted),
		fmt.Sprintf("- Source loaded: %t", diag.SourceLoaded),
		fmt.Sprintf("- Extraction succeeded: %t (selected_format=%s)", diag.ExtractionSucceeded, selectedFmt),
	}
	if len(diag.AlternateFormatsTried) > 0 {
		alts := make([]string, 0, len(diag.AlternateFormatsTried))
		for _, a := range diag.AlternateFormatsTried {
			statusStr := "no HTTP status"
			if a.HTTPStatus != nil {
				statusStr = fmt.Sprintf("HTTP %d", *a.HTTPStatus)
			}
			alts = append(alts, fmt.Sprintf("%s (%s) -> loaded=%t, extracted=%t, %s", a.Format, a.URL, a.SourceLoaded, a.ExtractionSucceeded, statusStr))
		}
		lines = append(lines, "- Alternate official formats tried: "+strings.Join(alts, "; "))
	}
	exp := diag.ExpectedRecords
	if exp == nil {
		exp = fallbackExpected
	}
	if exp != nil && *exp > 0 {
		ver := 0
		if diag.VerifiedRecordsCount != nil {
			ver = *diag.VerifiedRecordsCount
		}
		mis := *exp - ver
		if mis < 0 {
			mis = 0
		}
		if diag.MissingRecordsCount != nil {
			mis = *diag.MissingRecordsCount
		}
		lines = append(lines, fmt.Sprintf("- Record completeness: %d verified of %d expected (%d missing)", ver, *exp, mis))
	}
	if diag.FailureStage != "" || diag.FailureReason != "" {
		lines = append(lines, fmt.Sprintf("- Diagnostic status: stage=%s, detail=%s", diag.FailureStage, diag.FailureReason))
	}
	return strings.Join(lines, "\n")
}

// ResearchCore encapsulates the core business logic of the research subagent.
type ResearchCore struct {
	Ollama         *OllamaClient
	Coordinator    *api.CoordinatorClient
	Model          string
	ResearchAPIURL string
	InternalToken  string
	HTTPClient     *http.Client
}

// NewResearchCore creates a new instance of ResearchCore.
func NewResearchCore(ollama *OllamaClient, coordinator *api.CoordinatorClient, model string) *ResearchCore {
	if model == "" {
		model = "gemma4:e2b"
	}
	apiURL := strings.TrimRight(strings.TrimSpace(os.Getenv("RESEARCH_API_URL")), "/")
	if apiURL == "" {
		apiURL = "http://localhost:8180"
	}
	token := strings.TrimSpace(os.Getenv("INTERNAL_SERVICE_TOKEN"))
	if token == "" {
		token = "local-dev-token"
	}
	return &ResearchCore{
		Ollama:         ollama,
		Coordinator:    coordinator,
		Model:          model,
		ResearchAPIURL: apiURL,
		InternalToken:  token,
		HTTPClient:     &http.Client{Timeout: 35 * time.Second},
	}
}

func (c *ResearchCore) enrichPromptWithRetrieval(ctx context.Context, prompt string, history []Message) string {
	client := c.HTTPClient
	if client == nil {
		client = &http.Client{Timeout: 35 * time.Second}
	}
	apiBase := strings.TrimRight(c.ResearchAPIURL, "/")
	if apiBase == "" {
		apiBase = "http://localhost:8180"
	}
	token := c.InternalToken
	if token == "" {
		token = "local-dev-token"
	}

	expected := ExtractExpectedRecordCount(prompt)
	urls := ExtractURLs(prompt)
	if len(urls) == 0 {
		lower := strings.ToLower(prompt)
		if strings.Contains(lower, "pdf") || strings.Contains(lower, "link") || strings.Contains(lower, "report") || strings.Contains(lower, "publication") {
			for i := len(history) - 1; i >= 0; i-- {
				if history[i].Role == "user" {
					if prev := ExtractURLs(history[i].Content); len(prev) > 0 {
						urls = prev
						break
					}
				}
			}
		}
	}

	var retrievedBlocks []string
	var diagNotes []string
	anyExtracted := false
	anyShortfall := false

	// 1. Direct URL scraping with official alternate-format recovery
	for i, targetURL := range urls {
		if i >= 3 {
			break
		}
		reqBody := map[string]interface{}{
			"url":                   targetURL,
			"try_alternate_formats": true,
			"max_chars":             24000,
		}
		if expected != nil {
			reqBody["expected_records"] = *expected
		}
		rawBody, _ := json.Marshal(reqBody)
		req, err := http.NewRequestWithContext(ctx, "POST", apiBase+"/scrape", bytes.NewReader(rawBody))
		if err != nil {
			continue
		}
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("X-Internal-Token", token)

		resp, err := client.Do(req)
		if err != nil {
			anyShortfall = true
			diag := RetrievalDiagnostics{
				BrowsingAvailable:   false,
				RequestAttempted:    true,
				SourceLoaded:        false,
				ExtractionSucceeded: false,
				FailureStage:        "browsing_unavailable",
				FailureReason:       fmt.Sprintf("Research API /scrape unreachable: %v", err),
				ExpectedRecords:     expected,
			}
			log.Printf("Mustafa RETRIEVAL_LOG url=%s browsing_available=false request_attempted=true source_loaded=false extraction_succeeded=false err=%v", targetURL, err)
			diagNotes = append(diagNotes, FormatRetrievalDiagnostics(targetURL, diag, expected))
			continue
		}
		respBytes, _ := io.ReadAll(resp.Body)
		resp.Body.Close()

		if resp.StatusCode != http.StatusOK {
			anyShortfall = true
			diag := RetrievalDiagnostics{
				BrowsingAvailable:   true,
				BrowsingBackends:    []string{"research-api"},
				RequestAttempted:    true,
				SourceLoaded:        false,
				ExtractionSucceeded: false,
				FailureStage:        "source_load_failed",
				FailureReason:       fmt.Sprintf("Research API /scrape HTTP %d", resp.StatusCode),
				ExpectedRecords:     expected,
			}
			log.Printf("Mustafa RETRIEVAL_LOG url=%s browsing_available=true request_attempted=true source_loaded=false extraction_succeeded=false http_status=%d", targetURL, resp.StatusCode)
			diagNotes = append(diagNotes, FormatRetrievalDiagnostics(targetURL, diag, expected))
			continue
		}

		var scrapeResp ScrapeAPIResponse
		if err := json.Unmarshal(respBytes, &scrapeResp); err != nil {
			anyShortfall = true
			continue
		}
		d := scrapeResp.Diagnostics
		log.Printf(
			"Mustafa RETRIEVAL_LOG url=%s browsing_available=%t request_attempted=%t source_loaded=%t extraction_succeeded=%t alt_formats_tried=%d failure_stage=%s",
			targetURL, d.BrowsingAvailable, d.RequestAttempted, d.SourceLoaded, d.ExtractionSucceeded, len(d.AlternateFormatsTried), d.FailureStage,
		)
		diagNotes = append(diagNotes, FormatRetrievalDiagnostics(targetURL, d, expected))
		if d.FailureStage == "partial_records" || !d.ExtractionSucceeded {
			anyShortfall = true
		}
		chosen := scrapeResp.Result
		if chosen == nil {
			chosen = scrapeResp.PartialResult
		}
		if chosen != nil && strings.TrimSpace(chosen.Summary) != "" {
			anyExtracted = true
			retrievedBlocks = append(retrievedBlocks, fmt.Sprintf("[Source: %s | Title: %s | URL: %s]\n%s", chosen.Source, chosen.Title, chosen.URL, chosen.Summary))
		}
	}

	// 2. Fallback / research search when no URLs provided or URL extraction failed
	if len(urls) == 0 || !anyExtracted {
		reqBody := map[string]interface{}{
			"query":       prompt,
			"tier":        2.5,
			"max_results": 5,
		}
		if expected != nil {
			reqBody["expected_records"] = *expected
		}
		rawBody, _ := json.Marshal(reqBody)
		req, err := http.NewRequestWithContext(ctx, "POST", apiBase+"/research", bytes.NewReader(rawBody))
		if err == nil {
			req.Header.Set("Content-Type", "application/json")
			req.Header.Set("X-Internal-Token", token)
			resp, err := client.Do(req)
			if err != nil {
				anyShortfall = true
				diag := RetrievalDiagnostics{
					BrowsingAvailable:   false,
					RequestAttempted:    true,
					SourceLoaded:        false,
					ExtractionSucceeded: false,
					FailureStage:        "browsing_unavailable",
					FailureReason:       fmt.Sprintf("Research API /research unreachable: %v", err),
					ExpectedRecords:     expected,
				}
				log.Printf("Mustafa RETRIEVAL_LOG query_search browsing_available=false request_attempted=true source_loaded=false extraction_succeeded=false err=%v", err)
				diagNotes = append(diagNotes, FormatRetrievalDiagnostics("research-search", diag, expected))
			} else {
				respBytes, _ := io.ReadAll(resp.Body)
				resp.Body.Close()
				var searchResp SearchAPIResponse
				if resp.StatusCode == http.StatusOK && json.Unmarshal(respBytes, &searchResp) == nil {
					d := searchResp.Diagnostics
					log.Printf(
						"Mustafa RETRIEVAL_LOG query_search browsing_available=%t request_attempted=%t source_loaded=%t extraction_succeeded=%t results=%d failure_stage=%s",
						d.BrowsingAvailable, d.RequestAttempted, d.SourceLoaded, d.ExtractionSucceeded, len(searchResp.Results), d.FailureStage,
					)
					diagNotes = append(diagNotes, FormatRetrievalDiagnostics("research-search", d, expected))
					if len(searchResp.Results) == 0 || (d.MissingRecordsCount != nil && *d.MissingRecordsCount > 0) {
						anyShortfall = true
					}
					for i, item := range searchResp.Results {
						if strings.TrimSpace(item.Summary) != "" {
							anyExtracted = true
							retrievedBlocks = append(retrievedBlocks, fmt.Sprintf("[%d] Source: %s | Title: %s\nSummary: %s\nLink: %s", i+1, item.Source, item.Title, item.Summary, item.URL))
						}
					}
				} else {
					anyShortfall = true
				}
			}
		}
	}

	diagSection := ""
	if len(diagNotes) > 0 {
		diagSection = "\n\n[RETRIEVAL DIAGNOSTICS]\n" + strings.Join(diagNotes, "\n\n")
	}

	if anyExtracted && !anyShortfall {
		return fmt.Sprintf("%s\n\n[VERIFIED RETRIEVED CONTENT]\n%s%s", prompt, strings.Join(retrievedBlocks, "\n\n"), diagSection)
	}
	if anyExtracted {
		return fmt.Sprintf("%s\n\n[VERIFIED PARTIAL RESULTS]\n%s%s\n\nIMPORTANT: Report retrieval diagnostics (browsing availability, request attempted, source loaded, extraction succeeded, alternate official formats tried), return all verified partial results above, and explicitly identify missing records.", prompt, strings.Join(retrievedBlocks, "\n\n"), diagSection)
	}
	return fmt.Sprintf("%s%s\n\nIMPORTANT: No verified source content could be extracted. Report retrieval diagnostics (browsing availability, request attempted, source loaded, extraction succeeded, alternate official formats tried), verified partial results (None), and exact missing records without fabricating data.", prompt, diagSection)
}

func (c *ResearchCore) postToCallback(ctx context.Context, callbackURL string, contextID string, taskID string, content string, token string) {
	if callbackURL == "" {
		return
	}

	log.Printf("Mustafa: Posting results to callback URL: %s", callbackURL)

	payload := map[string]interface{}{
		"context_id": contextID,
		"task_id":    taskID,
		"content":    content,
		"status":     "completed",
		"timestamp":  time.Now().Format(time.RFC3339),
	}

	data, err := json.Marshal(payload)
	if err != nil {
		log.Printf("Mustafa: Failed to marshal callback payload: %v", err)
		return
	}

	req, err := http.NewRequestWithContext(ctx, "POST", callbackURL, strings.NewReader(string(data)))
	if err != nil {
		log.Printf("Mustafa: Failed to create callback request: %v", err)
		return
	}

	req.Header.Set("Content-Type", "application/json")
	if token != "" {
		if !strings.HasPrefix(token, "Bearer ") {
			token = "Bearer " + token
		}
		req.Header.Set("Authorization", token)
	}

	client := &http.Client{Timeout: 10 * time.Second}
	resp, err := client.Do(req)
	if err != nil {
		log.Printf("Mustafa: Callback POST failed: %v", err)
		return
	}
	defer resp.Body.Close()

	if resp.StatusCode >= 300 {
		log.Printf("Mustafa: Callback returned status %d", resp.StatusCode)
	} else {
		log.Printf("Mustafa: Callback successful.")
	}
}

// Execute handles the research task logic and yields events.
func (c *ResearchCore) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		taskMsg := execCtx.Message
		if taskMsg == nil || len(taskMsg.Parts) == 0 {
			return
		}

		// Initial acknowledgment
		if !yield(a2a.NewSubmittedTask(execCtx, taskMsg), nil) {
			return
		}
		if !yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateWorking, nil), nil) {
			return
		}

		// Extract Bearer token, history, prompt, and callback URL from parts
		token := ""
		var prompt string
		var history []Message
		callbackURL := ""

		for _, p := range taskMsg.Parts {
			s := fmt.Sprint(p.Content)
			if strings.HasPrefix(s, "Bearer ") {
				token = s
			} else if strings.Contains(s, "/callback") || strings.Contains(s, "HIVE_CALLBACK") {
				callbackURL = s
			} else if p.MediaType == "application/vnd.nefertiti.history+json" {
				var histMsgs []struct {
					Role    string
					Content string
				}
				if err := json.Unmarshal([]byte(p.Text()), &histMsgs); err == nil {
					for _, hm := range histMsgs {
						role := hm.Role
						if role != "user" && role != "system" && role != "assistant" {
							role = "assistant"
						}
						history = append(history, Message{Role: role, Content: hm.Content})
					}
				}
			} else if prompt == "" {
				prompt = s
			}
		}

		// Also check Metadata for callback_url
		if callbackURL == "" && taskMsg.Metadata != nil {
			if val, ok := taskMsg.Metadata["callback_url"]; ok {
				callbackURL = fmt.Sprint(val)
			} else if val, ok := taskMsg.Metadata["callbackUrl"]; ok {
				callbackURL = fmt.Sprint(val)
			}
		}

		if prompt == "" {
			prompt = "No prompt provided."
		}

		// Retrieve verified live sources & 4-stage diagnostics via Research API before LLM synthesis
		enrichedPrompt := c.enrichPromptWithRetrieval(ctx, prompt, history)

		// Initialize history with the system prompt
		history = append([]Message{{Role: "system", Content: SystemPrompt}}, history...)

		if !yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Mustafa is synthesizing verified retrieval findings...")), nil) {
			return
		}

		// Ensure the latest enriched prompt is always at the end of the history
		history = append(history, Message{Role: "user", Content: enrichedPrompt})

		// Stream from Ollama using the Chat API for multi-turn context
		resCh, errCh := c.Ollama.StreamChat(c.Model, history)

		fullResponse := ""
		for resCh != nil || errCh != nil {
			select {
			case chunk, ok := <-resCh:
				if !ok {
					resCh = nil
					continue
				}
				fullResponse += chunk
				if !yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart(chunk)), nil) {
					return
				}
			case err, ok := <-errCh:
				if !ok {
					errCh = nil
					continue
				}
				log.Printf("Mustafa: Ollama error: %v", err)
				_ = yield(a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Mustafa: Ollama error: "+err.Error())), nil)
				return
			case <-ctx.Done():
				return
			}
		}

		// Optional: Verify findings with Coordinator (passing the extracted token)
		if c.Coordinator != nil {
			if err := c.Coordinator.VerifyFindings(ctx, execCtx.ContextID, "Mustafa: Verifying findings with Coordinator...", token); err != nil {
				log.Printf("Mustafa: Coordinator verification failed: %v", err)
			}
		}

		// Trigger callback if present (moved inside the execution function)
		if callbackURL != "" {
			c.postToCallback(ctx, callbackURL, execCtx.ContextID, string(execCtx.TaskID), fullResponse, token)
		}

		// Final terminal state
		yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
	}
}
