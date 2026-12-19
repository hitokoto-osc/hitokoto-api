//go:build windows

// Fixed HTTP/1.1 connections to a loopback-only benchmark server.
// Measure header and body latency, including unsuccessful attempts.
package main

import (
	"encoding/json"
	"flag"
	"fmt"
	"io"
	"net/http"
	"os"
	"slices"
	"sync"
	"syscall"
	"time"
	"unsafe"
)

// Go's interrupt-time clock can round short requests to zero on Windows.
func counter(proc *syscall.LazyProc) int64 {
	var ticks int64
	ok, _, err := proc.Call(uintptr(unsafe.Pointer(&ticks)))
	if ok == 0 {
		panic(err)
	}
	return ticks
}

func main() {
	port := flag.Int("port", 0, "local server port")
	workers := flag.Int("c", 16, "connections")
	warm := flag.Duration("warm", 3*time.Second, "warm-up")
	sample := flag.Duration("sample", 10*time.Second, "measurement duration")
	rate := flag.Int("rate", 0, "total target requests per second, zero for saturation")
	flag.Parse()
	if *port < 1 || *workers < 1 || *sample <= 0 || *rate < 0 {
		flag.Usage()
		os.Exit(2)
	}
	url := fmt.Sprintf("http://127.0.0.1:%d/", *port)
	latencies := make([][]int64, *workers)
	errors := make([]int, *workers)
	kernel := syscall.NewLazyDLL("kernel32.dll")
	frequency := counter(kernel.NewProc("QueryPerformanceFrequency"))
	qpc := kernel.NewProc("QueryPerformanceCounter")
	origin := counter(qpc)
	now := func() time.Duration {
		return time.Duration((counter(qpc) - origin) * int64(time.Second) / frequency)
	}
	end := *warm + *sample
	var group sync.WaitGroup
	for i := range *workers {
		group.Go(func() {
			client := &http.Client{
				Transport:     &http.Transport{DisableCompression: true, MaxConnsPerHost: 1},
				Timeout:       3 * time.Second,
				CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
			}
			defer client.CloseIdleConnections()
			var next time.Duration
			if *rate > 0 {
				next = time.Duration(i) * time.Second / time.Duration(*rate)
			}
			for {
				if *rate > 0 {
					time.Sleep(next - now())
					next += time.Duration(*workers) * time.Second / time.Duration(*rate)
				}
				before := now()
				if before >= end {
					break
				}
				response, err := client.Get(url)
				ok := false
				if err == nil {
					n, readErr := io.Copy(io.Discard, response.Body)
					response.Body.Close()
					ok = response.StatusCode == 200 && n > 0 && readErr == nil
				}
				if before >= *warm {
					latencies[i] = append(latencies[i], (now() - before).Nanoseconds())
					if !ok {
						errors[i]++
					}
				}
			}
		})
	}
	group.Wait()
	times := slices.Concat(latencies...)
	slices.Sort(times)
	failed := 0
	for _, count := range errors {
		failed += count
	}
	if len(times) == 0 {
		panic("no requests in measurement window")
	}
	percentile := func(p int) float64 { return float64(times[(p*len(times)-1)/100]) / 1e6 }
	if err := json.NewEncoder(os.Stdout).Encode(map[string]any{
		"attempts": len(times), "errors": failed, "rps": float64(len(times)-failed) / sample.Seconds(),
		"p95_ms": percentile(95), "p99_ms": percentile(99),
	}); err != nil {
		panic(err)
	}
}
