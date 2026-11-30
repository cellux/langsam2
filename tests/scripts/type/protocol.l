(deftype Point [x y])

(defprotocol Describe
  (describe [v] :generic))

(extend-type Point
  Describe
  (describe [v] (str "point at " (get v :x) "," (get v :y))))

(describe (Point {:x 1 :y 2}))
