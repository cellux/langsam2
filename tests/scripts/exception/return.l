(list
  ((fn [] (try (return 1) (finally :f))))
  ((fn [] (try (return 1) (finally (return 2)))))
  ((fn [] (try (throw 'x) (catch e (return :caught)) (finally nil))))
  ((fn [] (try (try (return 1) (finally :f1)) (finally :f2)))))
