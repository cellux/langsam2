(do (deftype Point [x y])
    (let [p (Point {:x 1 :y 2})]
      (list (if-match [(Point q) p] (get q :x) :none)
            (if-match [(Int q) 5] q :none)
            (if-match [(Point q) 5] :bad :ok))))
