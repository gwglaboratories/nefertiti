package services

import (
	"archive/zip"
	"bytes"
	"fmt"
	"log"
	"os"
	"path"
	"path/filepath"
	"regexp"
	"strings"
)

// sanitizeZipPath cleans a candidate archive path and rejects absolute paths or directory traversal.
func sanitizeZipPath(raw string) string {
	cleaned := strings.ReplaceAll(strings.TrimSpace(raw), "\\", "/")
	if cleaned == "" {
		return ""
	}
	// Reject explicit absolute paths or any ".." segment before cleaning
	if strings.HasPrefix(cleaned, "/") {
		return ""
	}
	for _, seg := range strings.Split(cleaned, "/") {
		if seg == ".." {
			return ""
		}
	}
	cleaned = path.Clean(cleaned)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "/") || strings.HasPrefix(cleaned, "../") {
		return ""
	}
	return cleaned
}

// ProcessAIOutputToZip parses markdown code blocks and packages them into a ZIP archive.
// It also saves a copy to the local disk for manual verification.
func ProcessAIOutputToZip(content string, contextID string, projectID string) ([]byte, int, error) {
	log.Printf("Coder Crew: Processing content for context %s (Project: %s, Length: %d)", contextID, projectID, len(content))

	// 1. Find all triple-backtick code blocks using a positional regex
	// Group 1: code content. Handles \r?\n for different OS line endings.
	blockRe := regexp.MustCompile(`(?s)\x60\x60\x60(?:\w+)?\s*\r?\n(.*?)\r?\n\x60\x60\x60`)
	blockMatches := blockRe.FindAllStringSubmatchIndex(content, -1)

	if len(blockMatches) == 0 {
		return nil, 0, fmt.Errorf("no code blocks found")
	}

	buf := new(bytes.Buffer)
	zw := zip.NewWriter(buf)
	fileCount := 0

	// Regex for catching filename headers in various conversational formats
	// Catches: "File: name.py", "Save this as main.py", "**main.py**:", etc.
	fileHintRe := regexp.MustCompile(`(?i)(?:File|Filename|Path|Save\s+this\s+as|Here\s+is)\s*(?::)?\s*(?:\*\*)?\s*([a-zA-Z0-9._/-]+\.[a-z0-9]+)`)
	langRe := regexp.MustCompile("\x60\x60\x60(\\w+)")
	commentRe := regexp.MustCompile(`^(?://|#|/\*|--)\s*([a-zA-Z0-9._/-]+\.[a-z0-9]+)`)

	lastSearchPos := 0
	for _, matchIdx := range blockMatches {
		blockStartPos := matchIdx[0]
		blockContentStart := matchIdx[2]
		blockContentEnd := matchIdx[3]

		// Extract language tag (e.g. ```python)
		fullHeader := content[blockStartPos:blockContentStart]
		langTag := "txt"
		if langRe.MatchString(fullHeader) {
			langTag = langRe.FindStringSubmatch(fullHeader)[1]
			// Map common aliases
			switch langTag {
			case "python":
				langTag = "py"
			case "javascript", "js":
				langTag = "js"
			case "typescript", "ts":
				langTag = "ts"
			case "golang":
				langTag = "go"
			case "markdown":
				langTag = "md"
			}
		}

		code := content[blockContentStart:blockContentEnd]

		// 2. Search for filename hint in the "neighborhood" text before THIS block
		neighborhood := content[lastSearchPos:blockStartPos]
		var filename string

		// Search backwards in neighborhood for the latest filename hint
		hintMatches := fileHintRe.FindAllStringSubmatch(neighborhood, -1)
		if len(hintMatches) > 0 {
			filename = strings.Trim(hintMatches[len(hintMatches)-1][1], "* ` :")
		}

		// Fallback 1: Neighborhood Comment Inference (inside the first 3 lines of code)
		if filename == "" {
			firstLines := strings.SplitN(code, "\n", 4)
			for i := 0; i < len(firstLines) && i < 3; i++ {
				line := strings.TrimSpace(firstLines[i])
				if cMatch := commentRe.FindStringSubmatch(line); len(cMatch) > 1 {
					filename = cMatch[1]
					break
				}
			}
		}

		// Sanitize candidate path to prevent ZIP Slip / absolute path entries
		filename = sanitizeZipPath(filename)

		// Fallback 2: Language-aware generic name
		if filename == "" {
			filename = fmt.Sprintf("generated_file_%d.%s", fileCount+1, langTag)
		}

		// 3. Add to zip
		f, err := zw.Create(filename)
		if err == nil {
			_, _ = f.Write([]byte(code))
			fileCount++
		}

		lastSearchPos = matchIdx[1] // End of current block
	}

	if fileCount == 0 {
		return nil, 0, nil // No files found, no error, just empty
	}

	err := zw.Close()
	if err != nil {
		return nil, 0, err
	}

	zipData := buf.Bytes()

	// Local Persistence Logic
	outDir := strings.TrimSpace(os.Getenv("CODER_OUTPUT_DIR"))
	if outDir == "" {
		outDir = filepath.Join("subagents", "coder-crew", "output")
	}
	if err := os.MkdirAll(outDir, 0755); err != nil {
		log.Printf("Coder Crew: Warning: failed to create output directory %s: %v", outDir, err)
	} else {
		// Save as [projectID].zip
		localFilename := fmt.Sprintf("%s.zip", projectID)
		if err := os.WriteFile(filepath.Join(outDir, localFilename), zipData, 0644); err != nil {
			log.Printf("Coder Crew: Warning: failed to save archive %s/%s: %v", outDir, localFilename, err)
		} else {
			log.Printf("Coder Crew: Saved local project archive to %s/%s", outDir, localFilename)
		}
	}

	return zipData, fileCount, nil
}
