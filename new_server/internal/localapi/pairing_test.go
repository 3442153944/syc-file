package localapi

import (
	"net/http/httptest"
	"strings"
	"testing"
)

type pairingHandlers struct {
	fakeHandlers
	action string
	id     string
}

func (h *pairingHandlers) Pairing(action, id string) (any, error) {
	h.action, h.id = action, id
	return map[string]any{"pending": []string{}}, nil
}

func TestPairingIPC(t *testing.T) {
	server := &Server{info: RuntimeInfo{Token: "test-only"}}
	h := &pairingHandlers{}
	router := server.routes(h)
	for _, tc := range []struct {
		method, token, body string
		status              int
		action, id          string
	}{
		{"GET", "", "", 401, "", ""},
		{"POST", "wrong", `{"action":"approve","id":"abc"}`, 401, "", ""},
		{"PUT", "test-only", "", 405, "", ""},
		{"POST", "test-only", "{", 400, "", ""},
		{"GET", "test-only", "", 200, "list", ""},
		{"POST", "test-only", `{"action":"approve","id":"abc"}`, 200, "approve", "abc"},
	} {
		h.action, h.id = "", ""
		r := httptest.NewRequest(tc.method, "/pairing", strings.NewReader(tc.body))
		r.Header.Set(TokenHeader, tc.token)
		w := httptest.NewRecorder()
		router.ServeHTTP(w, r)
		if w.Code != tc.status || h.action != tc.action || h.id != tc.id {
			t.Fatalf("%s returned %d, dispatched %q %q", tc.method, w.Code, h.action, h.id)
		}
	}
}
