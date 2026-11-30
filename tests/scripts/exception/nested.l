(let [log ""]
  (do
    (try
      (try (try (throw 'x) (finally (set! log (str log "a"))))
           (finally (set! log (str log "b"))))
      (catch e nil))
    log))
