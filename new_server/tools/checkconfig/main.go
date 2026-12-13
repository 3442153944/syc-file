// Command checkconfig validates a staged Windows deployment without starting the server.
package main

import (
	"os"
	"strconv"

	"syc-file/config"
)

func main() {
	if len(os.Args) != 3 {
		os.Exit(2)
	}
	// Parser errors can include configuration values. Only report success or failure.
	cfg, err := config.LoadFile(os.Args[1])
	if err != nil || config.Validate(cfg) != nil || strconv.Itoa(cfg.Server.Port) != os.Args[2] {
		os.Exit(1)
	}
}
