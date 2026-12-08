package services

import (
	"context"
	"iter"
	"log"

	"github.com/a2aproject/a2a-go/v2/a2a"
	"github.com/a2aproject/a2a-go/v2/a2asrv"
)

// AuthenticatorCore encapsulates the A2A task processing logic.
type AuthenticatorCore struct{}

// NewAuthenticatorCore creates a new instance of AuthenticatorCore.
func NewAuthenticatorCore() *AuthenticatorCore {
	return &AuthenticatorCore{}
}

// Execute handles A2A authentication tasks.
func (c *AuthenticatorCore) Execute(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		log.Printf("Authenticator: Received task %s", execCtx.TaskID)
		
		if !yield(a2a.NewSubmittedTask(execCtx, execCtx.Message), nil) {
			return
		}
		if !yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateWorking, nil), nil) {
			return
		}
		
		msg := a2a.NewArtifactEvent(execCtx, a2a.NewTextPart("Authenticator: Identity verified via mTLS. Use /token for JWT issuance and /jwks for key discovery."))
		if !yield(msg, nil) {
			return
		}
		
		yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCompleted, nil), nil)
	}
}

// Cancel handles task cancellation requests.
func (c *AuthenticatorCore) Cancel(ctx context.Context, execCtx *a2asrv.ExecutorContext) iter.Seq2[a2a.Event, error] {
	return func(yield func(a2a.Event, error) bool) {
		log.Printf("Authenticator: Cancellation requested for Task ID: %s", execCtx.TaskID)
		yield(a2a.NewStatusUpdateEvent(execCtx, a2a.TaskStateCanceled, nil), nil)
	}
}
