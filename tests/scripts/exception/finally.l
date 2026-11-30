(let [log ""]
  (do
    (try
      (try (throw 'x) (finally (set! log (str log "a"))))
      (catch e (set! log (str log "b")))
      (finally (set! log (str log "c"))))
    log))
